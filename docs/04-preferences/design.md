# 04-preferences: design

This document records the design of 04-preferences as it is built, PR by PR. Requirements are named by the ids
`specs/04-preferences.md` gives them. PR 1 built the settings store; PR 2 adds the settings window, the named action
设置 that opens it, and the page for 01's settings; PR 3 adds the tray icon and its menu, the named action 退出, the
startup entry and the 常规 page (section 5); PR 4 adds the theme mode, the accent, high contrast and the 外观 page
(section 6); PR 5 adds the hotkey table, the recorder and the 快捷键 page (section 7).

**GPUI (2026-12-18).** The settings window of section 1 is replaced by the management centre: a GPUI window
(`crates/ft-ui/src/centre.rs`) with a rail of functions (应用与动作, 剪贴板历史, 插件, 设置) and the pages under each, hosted
by `crates/ft-launcher-win/src/centre/` (one file per page where this document says `settings/…`; `centre/page.rs`
keeps the page order of section 13). What each page shows and does, the fields, the hub, the recorder, the tray, the
theme, the backup and the diagnostics are as the sections below say (section 14 has what the window became on
2026-12-23); the window itself, its classic controls, its
geometry and the desktop tests through it (including K-431 of section 4, whose `WM_RENDERER_RELEASE` is gone) are
not. `docs/07-gpui/design.md` has the arrangement and what is set aside.

## 1. The settings window (PR 2; replaced by the management centre, see above)

| Part | Where | What |
| --- | --- | --- |
| The window | `ft-launcher-win/src/centre/mod.rs` (was `settings/mod.rs`) | Now: a GPUI window with a taskbar button (REQ-402), made once at start and hidden; closing hides it, 设置 shows the same one. Before: an unowned top-level window, class `FinalTools.Settings`, created on the first run of 设置 and destroyed at close. |
| The pages | `settings/page.rs`, `settings/launcher.rs` | A list of pages beside the page shown. A page is an enum variant; PR 2 has one, 输入窗, which holds 01's settings (REQ-409). |
| Geometry, controls | `ft-ui/src/centre.rs` (were `settings/layout.rs`, `settings/controls.rs`) | Now: the rail, the page list and the page drawn by GPUI, `ft-ui`'s own lists, fields and switches. Before: a pure layout of 720 × 460 DIP in two columns, and classic user32 controls, owner-drawn lists and switches (section 3). |
| Fields | `ft-prefs-core/src/fields.rs` | Pure: the number rule (section 2), one change over the values in effect, the store's own check, and the waiting changes. |
| The action | `ft-actions-core/src/registry.rs` | 设置 is the eleventh named action: id `settings`, names 设置, 偏好设置, Settings, Preferences, and the owner's Traditional 設定, 偏好設定, 設置, 偏好設置. It is never switched off (SAFE-401): `actions.json` never holds it, and a session the program builds always offers it. |

The window counts as "another window" once it is up (D9): activating it hides the input window, the history and a
prompt, and a summon over it makes it the origin. While it opens it counts as the program's own. The input window and
the history hide only once the settings window's activation has finished: the deactivation toward it is posted to the
launcher's own window (`WM_SETTLE_DEACTIVATION`) and settled there, and it hides nothing if, by then, the same mode is
no longer shown, it was shown again, one of the program's own windows has the foreground or the input window is active
again, a menu, prompt or dialog is open, or a later deactivation is waiting. Hiding the still-active window inside its
own deactivation makes the system activate another window, and the settings window's activation then fails (evidence
round 1). If the message cannot be posted (a full message queue), the deactivation is handled at once, as before the
change, and the log names the error: a known limit, kept over leaving the window shown and inactive. A prompt needs
nothing: its own deactivation cancels it, and the launcher hides after the prompt has gone.

### 1.1 Changes and the one save

A value changes one field at a time. A choice or a switch makes its change at once. A number field's text becomes a
change at Enter, when the field loses the focus, at a page switch and at close (REQ-404). Each change waits in the
window, in the order the user made it, until the hub resolves it over the values in effect then. The hub takes the
link's value first, runs the store's own check before anything changes, and applies the value through the session,
whose `SaveSettings` is the commit's one save. While a field has typed text or a waiting change, a refresh from
outside leaves it alone (REQ-406).

## 2. The number fields

固定区显示数量 and 最近区显示数量 take an integer in the range the store's decoder enforces, 1 to 50; there is no second
copy of the range.

- White space at both ends is trimmed, including U+00A0 and U+3000. Full-width digits and signs read as ASCII.
- An optional sign, then digits, is an integer; anything else is not. A minus sign with digits is out of range.
- Leading zeros are dropped. More than five significant digits is out of range, so no length overflows.
- The edit's text limit is raised to the largest a one-line edit takes, so no paste is cut short; an insertion the
  control cut anyway (`EN_MAXTEXT`) that reads as an integer is out of range, whichever of its notifications comes
  first.
- Esc in a field puts back the value in effect and keeps the line under it.
- Only a reason on screen holds the window open at close, or the page at a page switch. A close asked while the hub
  resolves a change closes when that ends, unless a reason then shows.
- A value equal to the one in effect saves nothing.
- A refused value is not applied and not saved. The field shows the value in effect again, and the line under it
  says why: `不能为空，请填 1～50 的整数`, `「abc」不是整数，请填 1～50 的整数` or `「51」超出范围，请填 1～50 的整数`. The quoted
  text is the trimmed input, cut past 10 characters with `…`. The line clears at the next valid commit of that field,
  or when a value from outside changes it.

## 3. Switches, not classic check boxes

The page shows 搜索本机应用 and 显示最近区 as owner-drawn switches. A classic check box drawn in the dark palette keeps
a light box: measured on a private desktop by `tests/settings_window.rs`, 58 % of its box is bright, against none of
the switch's. The switch keeps its state itself, turns over on a click or Space, and reports `BN_CLICKED`.

## 4. Declared values

| Value | Declared | Rests on |
| --- | --- | --- |
| K-431 reference | The launcher hidden 6.5 s after the open's own warm-up: a summon, the query `shezhi` shown and drawn, cleared, hidden as a user would; read twice, first at that time and then with the drawing factory replaced | The query's drawing is 01's and stays for the process's life (no release at a hide), so it belongs in the reference, not in what the settings window leaves. The empty baseline (summon and Esc, 6.5 s) is still measured and printed. |
| K-431 fallback time | 10 s after the settings window closes | The segment heap gives freed memory back; the launcher's own tests settle in 4.5 s (history) and 6.5 s (launcher). 10 s leaves margin. |
| K-431 line | The reading with the drawing factory replaced at most 4 MiB above the reference read the same way; asserted for the four samples after the first close and for cycles 2 to 5 | The owner's ruling after evidence round 3 ("+4 MB"), replacing the 3 MiB of the ruling after the stopped gate, which had replaced "+6 MiB raw". In evidence round 3 the five cycles settled at +2.17 to +2.39 MiB with GDI and USER at 17 and 18, so the settings window does not leak; a 0.61 MiB margin was not worth a formal gate failing by chance, and 4 MiB still catches a window that is truly not released (+7 MiB or more). Replacing the factory lets go of the software rasteriser's per-worker scratch, whose number no condition can bound (below). No block size is in any condition. |
| K-431 limit | At most 50 MiB of private bytes in every first reading: the reference after the query, the four samples and cycles 2 to 5 | Section 9. Private bytes are the commit charge (`PrivateUsage`), not resident pages. The empty baseline and the open window (`2-open`) are printed only: the baseline was below the reference in every run, and the scenario bounds the window once it is closed, not while it is open. |
| K-431 objects | GDI and USER after each later open and close no higher than after the first | The first open adds GDI objects once (9 to 17 on the desktop, in all three runs); later opens and closes added none. |

**Why two readings.** The input window draws through a Direct2D render target of the software type (01's `render.rs`).
Its software rasteriser draws text on the system thread pool's workers, and the Direct2D factory keeps a heap block of
932,576 bytes for each worker that drew, plus one of its own; replacing the factory gives them back at once. 02 recorded
this in its phase 6b (`docs/02-clipboard/design.md:211-230`, the comment on `Renderer::release_at_history_hide`). Their
number is set by the last frame with text: in the second desktop gate, at `2e613f1`, the reference after the query held
4 of them and cycle 4 held 9, so cycle 4 read +6.51 MiB against the reference and crossed the +6 MiB line then in force,
while with the blocks' change taken out it was +2.06 MiB. No bound on their number was found. The settings window makes
none: it draws with user32 and GDI and creates no Direct2D object; the blocks change at each open because the test opens
it through the input window, which draws the query first. So K-431 reads every point twice: first at that time, for the
50 MiB limit, then after the factory is replaced through a test-only command, for the line.

Measured only on a private window station (a probe built from the launcher's own `Renderer`, not committed; station
figures, not the desktop's): the blocks are not Rust allocations (a counting allocator saw no request of that size or of
400 KB or more); their size stays 932,576 bytes at 640 × 232 px at DPI 96 and at 1920 × 1080 px at DPI 192; each frame
leaves as many as its text drawing used (the query's four lines 2 to 6, forty long lines up to 12, a frame with no text
exactly 1); 52 s without a frame frees none; replacing the factory frees all of them at once, and a new factory's frames
with no text leave none.

**The test-only command.** `WM_RENDERER_RELEASE` (`WM_APP + 0x36`) is declared in `memprobe.rs` and handled beside
`WM_MEMPROBE` in `app.rs`; both exist only in the desktop-tests build (`#[cfg(feature = "desktop-tests")]`), as does
`Renderer::factory_identity` in `render.rs`, which gives the factory's interface pointer as a number. The handler calls
the existing `Renderer::release_at_history_hide` and compares the factory's identity before and after it. That method
makes the new factory while the old one is still held, and when `D2D1CreateFactory` fails it only logs and keeps the old
one. So the handler answers 1 plus the microseconds the call took only when the factory is a new object; −2 when it is
the same object, logged as not replaced; and −1 with no renderer. The test sends the command itself and checks the
send's own status, so it fails saying only what is known: the send failed or timed out, the launcher had no renderer, or
the factory was not replaced. A kept factory at the reference would raise the line and hide a real increase. The release
build, an ordinary build and 01's own release at a hide from the history mode are unchanged. After a replacement the
factory is cold: the next summon's first frame makes the rasteriser's state again, about 4 ms more as 02 measured.

**A report is a new one or the test stops.** Each attempt at a report removes the last one and checks that it is gone,
then sends `WM_MEMPROBE` checking the send's own status, so a report there afterwards was written by that send. 02's
probe is unchanged: it answers 1 whether or not the write succeeded and discards a write's error. So the test also
checks that the report is whole: it ends with a whole line, starts with the private row, and its last row before the
module rows is the `mapped` row, which the probe writes after every row the test reads (all 30 reports saved from the
earlier runs pass; a report cut off between two module rows would pass too, and the module list is a diagnostic only).
Another program briefly holding the file can leave the removal pending and the write failing. A failed step (the
removal, the absence, a missing, unreadable or incomplete report) is printed and the attempt repeated, up to four
attempts 30 ms apart; then the test fails, naming the reading and the last failed step, and why a write failed is not
known to the test. The reading's time is when the accepted attempt's send began. The second reading follows the first
within a fraction of a second (the delay is printed per reading), so a report that was not rewritten would otherwise be
read as the second reading; at the reference that would raise the line. The private bytes are unavailable, never 0,
where the report does not give them: the probe writes 0 when `GetProcessMemoryInfo` fails, and a running process always
has some.

The desktop test `k431_after_closing_settings_memory_falls_back` takes the empty baseline, then the reference after the
query, read twice, opens the window, walks every page, closes it and waits the fallback time. It reads four samples, the
first at 10 s and then about 1.2 s apart, and opens and closes the window until there have been five cycles, each read
as long after its close as sample one was. The 10 s fall-back is judged on the first reading's time. Every reading prints
when its report was asked for and when it was back (the reference's on a clock started at its hide), and each second
reading, timed when its report is back before anything is printed or saved, prints its delay after the first's: nine
of each. Sample 1's first reading and each later cycle's are the process as the close leaves it. The first
readings of samples 2 to 4 follow the previous sample's replacement with no frame between, so their factory is cold and
holds no scratch; they are labelled so in the printed line and in the 50 MiB failure. This order keeps two readings at
every point, as ruled: no order gives both four untouched samples and four immediate second readings. The limit is
asserted on the first readings of the reference, the samples and cycles 2 to 5, the line on the second readings of the
samples and cycles 2 to 5, GDI and USER for cycles 2 to 5. Those are collected and all printed before the test fails,
and a pass condition whose figure is unavailable fails, naming why. A measurement that cannot be made stops the test at
once, because nothing after it could be compared: a send that failed or timed out, a report that was not rewritten, a
replacement not confirmed. Printed and never compared: the count of the rasteriser's blocks before and after each
replacement and the time it took, the change against the first reference with the blocks' change taken out, the threads,
the region outside the heaps that the open grew, and a summary from cycle to cycle. The private bytes, heap total,
threads, modules and block counts are printed as unavailable, with the reason, where the report does not give them. The
summary names those of the five cycle records (both readings' private bytes, the first reading's blocks and threads)
and every report that could not be saved; other unavailable figures appear only in their reading's line. The memory
probe's full report at each reading is saved outside the repository.

**A frame after a replacement.** The test cannot see pixels, and the update region it waits on is empty once painting
begins, before the frame is drawn: the launcher calls `BeginPaint` before it draws, and `BeginPaint` validates the
update region (the `GetUpdateRect` page). The evidence that a later cycle's open drew a text frame after the last
replacement is the count of the rasteriser's blocks in that cycle's first reading, since the blocks come only from a
frame with text. A cycle from 2 to 5 whose first reading holds none is printed as a warning; that and a count that is
unavailable are named in the summary. It is never a pass condition.

**What the comparison can and cannot catch.** In evidence round 3, the first run with real replacements, the second
readings of sample 1 and cycles 2 to 5 sat +2,273,280 to +2,510,848 bytes above `1c` (+2.17 to +2.39 MiB). Under the 4
MiB line, an added amount kept after a close that raises the private bytes one for one passes while it stays under about
1.61 to 1.83 MiB: 1,683,456 bytes at cycle 5, 1,921,024 at sample 1. A window that is truly not released, +7 MiB or
more, fails. The comparison cannot catch an increase that the commit charge does not show, or one that other memory
falling hides (sample 4 below).

The reference's warm-up hides after the query is cleared, while each open hides the input window from the query's four
lines, so the render target each leaves behind need not be the same size. In the second readings that cancels: the
replacement drops the target and the factory, so neither holds a target or a factory state. In the first readings it
does not cancel.

**Evidence round 3, at `0e9196d`** (`gate-pr2/evidence3.md`, `evidence3.log`; 15 passed, 85.31 s). DPI 144. Every
replacement that found the rasteriser's blocks took them to zero (5, 7, 7, 7, 10 and 11 blocks), in 1.14 to 1.32 ms; the
three at the cold samples 2 to 4 found none and took 32 to 34 us. `1b-after-query` read 15,122,432 bytes and
`1c-after-query-released` 8,572,928. The first readings peaked at 22,519,808 (cycle 5), under 50 MiB. Second readings
against `1c`: sample 1 +2,273,280, samples 2 and 3 +212,992 and +192,512, sample 4 −3,203,072, cycles 2 to 5 +2,428,928,
+2,494,464, +2,498,560 and +2,510,848, each 54 to 64 ms after its first reading. Threads 30 to 33, GDI and USER (17, 18)
in every cycle, no report retried, no figure unavailable, no cycle without blocks.

Seen in evidence round 3 and in all four runs of the third gate: `d3d10warp.dll` was absent from every reading taken after a replacement before
the next frame, and the test lists it as unloaded at sample 4. At sample 4, 13.3 s after the first close and with no
frame since sample 1's replacement, the private region of about 3.4 MB outside the heaps (3,395,584 bytes after each
close, at the same base as the baseline's 1,802,240) was gone as well, and the private bytes fell to 5,353,472, below
the empty baseline's 7,819,264. *Inference:* most of the increase that stays after a replacement (+2.17 to +2.39 MiB)
lives in that region and in heap slack tied to the software rasteriser, released some seconds after its module goes.
This was not investigated further.

Measured on the desktop, first readings (private bytes, at 144 DPI; "without the blocks" is the change against the
reference less the change in 932,576-byte blocks, a diagnostic and not a criterion):

| Point | Evidence round 1, at `6ce77c4` | Evidence round 2, at `ff34e19` | Second gate, at `2e613f1` (stopped) |
| --- | --- | --- | --- |
| Empty baseline | 7,901,184 | 7,897,088 | 7,753,728 |
| Reference after the query | 15,269,888, 5 blocks | 17,985,536, 8 blocks | 13,971,456, 4 blocks |
| Window open, every page walked | 25,161,728, 5 blocks | 25,837,568, 6 blocks | 25,669,632, 6 blocks |
| Samples 1 to 4 after the first close (10.0 to 13.3 s) | 5 blocks: + 1.66 to + 1.67 MiB; the same without the blocks | 6 blocks: − 0.16 MiB; without the blocks + 1.61 to + 1.62 MiB | 6 blocks: + 3.46 to + 3.47 MiB; without the blocks + 1.68 to + 1.69 MiB |
| Cycle 2 | 8 blocks: + 4.50 MiB; without + 1.83 MiB | 7 blocks: + 0.80 MiB; without + 1.69 MiB | 6 blocks: + 3.63 MiB; without + 1.85 MiB |
| Cycle 3 | — | 7 blocks: + 1.02 MiB; without + 1.91 MiB | 7 blocks: + 4.58 MiB; without + 1.91 MiB |
| Cycle 4 | — | 5 blocks: − 0.75 MiB; without + 1.91 MiB | 9 blocks: + 6.51 MiB; without + 2.06 MiB |
| Cycle 5 | — | 5 blocks: − 1.00 MiB; without + 1.66 MiB | 7 blocks: + 4.72 MiB; without + 2.05 MiB |
| Threads, cycles 1 to 5 | 31; 33 | 28; 31; 33; 33; 31 | 27; 29; 30; 31; 29 |
| GDI, USER | (9, 18) before the first open; (17, 18) after every close | the same | the same |

The blocks ranged from 4 to 9 across the three runs. With their change taken out, every reading after a close sits at
the reference plus 1.61 to 2.06 MiB. About 1.45 to 1.50 MiB of that is one private region outside the heaps: it exists
from start (1,802,240 bytes), grows while the settings window is open (9,252,864) and keeps 3,395,584 bytes after every
close, in every cycle of the runs that recorded it; what owns it is not known. The rest is heap slack, the stacks of new
pool threads and small heap blocks.

## 5. The tray icon, 退出, autostart and the 常规 page (PR 3)

PR 3 builds the design of `pr3-sketch-v5.md` as the owner approved it on 2026-12-13, every owner question at its first
option.

| Part | Where | What |
| --- | --- | --- |
| The icon | `ft-launcher-win/src/tray.rs`, `tray_icon.rs` | One notification icon (`Shell_NotifyIconW`, version 4, `hWnd` plus `uID` 1, tip `FinalTools`), owned by the input window, added at start when 托盘图标 is on and kept in step with the preference by one rule in `tray.rs` (`sync`, `resync`, `refresh_icon`, `close`), which `tray_sync`, `TaskbarCreated`, a display change and the close path all go through; while the shell has not taken a wanted icon a timer tries again every 5 s, and a failed add is logged at most once a minute. The image is drawn at run time: a rounded tile in the fixed accent with a white F, its mask computed from the alpha, at `SM_CXSMICON` for the primary monitor's DPI (remade when the side differs, a first reveal after a DPI change included); a brand `.ico` replaces it later (the owner's note on Q1). |
| The menu | `tray.rs`, `dialogs.rs` | Four items: 显示输入窗 (the default), 剪贴板历史, a separator, 设置, 退出. Tracked by `track_menu_entries`, which takes the foreground first and shows no menu when it cannot (D8). Anchored at the icon's rectangle (`Shell_NotifyIconGetRect`), the pointer when that fails. |
| The click | `tray.rs`, `app.rs` | A left click toggles the input window (REQ-411): the press marks whether the window was shown, the select acts on that mark; a hover never replaces the mark; the keyboard's select acts on the state now. A hide from the tray runs the deactivation path, so the text is kept and the retention stamp moves. A show runs the second start's summon, which asks no gate (REQ-423). |
| 退出 | `ft-actions-core/src/registry.rs`, `ft-launcher-core/src/session.rs`, `app.rs` | The twelfth named action, id `quit`, names 退出, 退出 FinalTools, Quit, Exit; no Traditional names, no confirm step; it can be switched off like any action. Its route hides, saves and asks the program to end (`Effect::Quit`); nothing is recorded in the recents or the learning. The one close path is `WM_CLOSE` on the input window: the icon is deleted and its remakes destroyed, both hot keys freed, the notice and the window destroyed; then the loop ends as before. |
| Nested loops | `app.rs` | While a prompt, menu or dialog of ours runs, or the settings window is in its system menu or a move or size loop (`GetGUIThreadInfo`), the tray does nothing and 退出 posts nothing; both log the refusal. Read at `on_tray`'s first line and `request_quit`'s, nowhere else. |
| Alt+F4 and `SC_CLOSE` | `app.rs` | `SC_CLOSE` on the input window is Esc for the shown mode; other system commands go to `DefWindowProcW`. `WM_CLOSE` to the notice hides it instead of destroying it. |
| Autostart | `ft-prefs-core/src/startup.rs`, `ft-launcher-win/src/startup.rs`, `src/autostart.rs`, `src/main.rs` | The Run value `FinalTools` with the data `"<exe>" --autostart`, at most 260 characters; the approval value of `StartupApproved\Run` read and never written. The pure crate classifies; the seam `StartupEntry` has two implementations: the registry in a normal build only, behind 03's power wall and its gate, and a file in the data folder in every test build. `--autostart` makes a second start hand over silently. |
| The 常规 page | `settings/general.rs`, `settings/page.rs`, `settings/mod.rs` | The first page (REQ-403): two switches, 开机启动 with a line under it and 托盘图标. The page shows what the system and the preferences hold, read again on entering the page, on returning to the window and after every click; no copy in `preferences.json`. |

### 5.1 Choices and their reasons

- **No state is borrowed across a shell call.** Whether `Shell_NotifyIconW` lets sent messages into the window
  procedure while it waits is not stated on its page (opened 2026-12-13, which says only "Sends a message to the
  taskbar's status area."), and is treated as possible; so is the same for `Shell_NotifyIconGetRect`. The tray lives
  beside the app state in its own cell, and that cell is never borrowed across a call either: the data a call needs
  is copied out, the call is made with the cell free, and the outcome is applied after. The registered
  `TaskbarCreated` id is kept in a plain `Cell`, so the window procedure's test for it borrows nothing. A sync, resync,
  icon refresh or close asked while a call is in flight (the rectangle query for the menu included) only sets a flag;
  when the outermost call returns the flags are carried out against the state then: the last 托盘图标 asked and whether
  the icon is shown, never arguments recorded earlier. A close wins over the rest, still deletes the icon, then
  destroys the windows, and is terminal: from its first moment every later request is ignored, so its rest runs once.
  The retry timer is decided once, by the outermost caller after the drain, and not at all after a close; a menu whose
  owner closed or whose icon went during the rectangle query is not shown. The test state line reads the tray without a
  panicking borrow. Unit tests replace the shell's two calls with stand-ins that call back into these entry points
  from inside the call.
- **One generation for the preferences.** A click on the 常规 page is applied against the values the page showed. The
  store counts the files it has accepted; a save asks for the generation it read, and a save over a later generation is
  refused (`SaveRefusal::Stale`). An outside edit of `preferences.json` accepted between the read and the save is
  applied first and the click merged once more; a second refusal shows 设置已被文件更改，请重试。 and writes nothing.
  Values that changed before the click (the entry rewritten under the open page) show the same line and write nothing.
- **The startup entry is read every time it is shown or acted on** (REQ-410): on entering the page, on returning to
  the window, before and after every click. Nothing is cached, so Task Manager's switch is seen on the next look; a
  click on values that changed meanwhile writes nothing and shows them as they are now.
- **On by default, once (2026-12-30).** `setup::start_with_windows` writes the entry at the first start of a version with
  this default, on a first install and after an update alike, also where the person had switched it off before: with no
  entry the two cannot be told apart. `startup-set` in the data folder is written after it, and what the person chooses
  from then on holds. An entry the system switched off is left, and so is one that starts another copy still on the disk.
  A start with `--data-dir` and a development build do nothing. The uninstaller takes `startup-set` away together with
  the entry, so an install on data that was kept goes on as it was: on is on again, off stays off.
- **Three startup states beyond the switch.** `Absent` (a Run value with no approval twin) shows as enabled; `Unknown`
  (approval bytes off the observed rule) shows as enabled with 无法识别系统的启动开关状态，按已启用显示。 and logs the
  bytes in hex, once per distinct value; `NotProvided` (no entry seam handed to the program) shows the switch off with
  此版本不提供开机启动。. A click on the switch of an entry the system disabled is refused with its note and writes
  nothing (Q6 a), decided on the entry as read at the click; an entry at another path shows on with its note (Q7 a).
- **The icon's handles.** The process-life pair (32 px and the small size) is drawn once at the program's start and
  never destroyed: the settings window class holds it and the shell may hold the small one. A settings window made
  with no program start (the headless harness) finds no pair and takes the system's shared icons, as in PR 2, so its
  first open adds no USER object. A remake after a DPI change is retired, and
  the retired ones are destroyed on the close path after `NIM_DELETE` returned, when the shell holds none of them.
- **A silent start is still a start.** `--autostart` changes only the hand-over of a second start; notices due at a
  start (REQ-408's reset report among them) show as at any start (Q8 a).
- **Tests never reach the machine's registry.** `src/autostart.rs` is compiled only into a normal build; every test
  build uses the file `startup-entry.json` in the data folder. A scan test in `src/gate.rs` holds every other file of
  the workspace to naming neither the two key paths nor a registry function that writes, and `src/main.rs` to declaring
  the writer's module once, under the cfg that keeps it out of every test build. A release proof kept with the plans,
  outside the repository, checks the import tables and the bytes of the release and the test build, each first proven
  to be the build it claims to be.

### 5.2 Limits

- **The approval format is observed, not documented.** No Microsoft page documents `StartupApproved\Run`; the rule
  (12 bytes, tag `02` enabled, `03` disabled, bytes 1 to 3 zero, the rest free) comes from community observation and is
  stated once, in `ft-prefs-core/src/startup.rs`. A value off the rule is `Unknown`, shown as enabled with its note, and
  the bytes are logged so the constants can be corrected from the owner's Task Manager check (the hand checks replace
  probe P5, which the owner cancelled).
- **The toggle's order of messages.** No page says whether a click on a notification icon deactivates the owner before
  the forwarded press arrives. If the deactivation comes first, the press marks the window hidden and one click hides
  and shows; the owner's hand check decides, and Q14 (b) is the fallback. The foreground after a summon from the tray
  is likewise not granted by any page: the window may be shown and not in front, as 01's fallback.
- **The tray is inert during our nested loops** (the owner accepted this residual): a left or right click on the icon
  while a prompt, menu or dialog is open, or while the settings window is in its system menu or being moved or sized,
  does nothing; 退出 chosen then posts nothing and logs it.
- **The tests' residuals** (sketch 7.6): the kit's `stop` checks the window handle's process and the child's state in
  two calls, between which the child can destroy its window while its pid lives on; the one real-key test (Alt+F4)
  checks the launcher in front after the desk is seen quiet, right before the chord, and the kit's own check before
  the key then accepts any window the test drives (the desk's editor among them). Both were accepted at PR 2's
  standard.
- **Two tests rest on behaviour no Microsoft page states:** that Alt+F4 becomes `SC_CLOSE` on the input window, and
  that a posted `SC_KEYMENU` opens the settings window's system menu with no key held. Each test prints one
  `PR3-OPEN-CLAIM` line with what it saw; when the system did not do it, the test passes without the claim (Alt+F4
  still fails if the program ends), and the claim stays unverified.
- **The startup entry's value types.** `RegGetValueW`'s page says "If the data type of the value does not meet this
  criteria, the function fails." So a `FinalTools` Run value that is not `REG_SZ`, or an approval value that is not
  `REG_BINARY`, reads as 无法读取开机启动状态。; a click on then writes `REG_SZ` over it. Whether `RRF_RT_REG_SZ` alone
  takes a `REG_EXPAND_SZ` value the page does not say, and nothing in this work probes the registry. With no Run value
  the approval value is not read. A value that grows between the size query and the read is read again at the size
  the call returns ("the function returns ERROR_MORE_DATA and stores the required buffer size in the variable pointed
  to by pcbData"), four times at most.
- **The scan is a tripwire, with known blind spots** (the owner's accepted residual): a test-only `cfg_attr` path to a
  module outside the scanned roots, and a writer in a root example, are not seen, and neither launcher binary the
  release proof reads shows what a separate test harness or example links.
- **The icon mask's bit order within a byte** (the leftmost pixel in the most significant bit) is not settled by the
  pages read; it is unverified, and the owner's look check covers the icon.
- **A summon from the tray and 03's bring-in.** A tray summon reaches 03's bring-in like a second start's, whose moment
  is `GetMessageTime()`, "the message time for the last message retrieved by the GetMessage function". The icon's
  callback is "sent" by the system (NOTIFYICONDATAW's page) and the page does not say whether it goes through the
  queue; if it does not, the time is that of an earlier message, so a copy made after it is not brought in and an
  older one can look younger by that gap.
- **A stale icon.** A process the kit kills after 5 s, or a shell that refuses `NIM_DELETE`, leaves an icon that
  vanishes when hovered (a refused delete is counted as a failure; the icon is taken as gone); a shell that refuses
  `NIM_ADD` and `NIM_MODIFY` is retried every 5 s while the preference is on.
- **The seam's quit skips a focus transfer.** 退出 through the test seam with a settings field still focused drops
  the typed text with one log line; the real menu takes the foreground first, which commits the field. The real menu's
  outcome is the owner's hand check.

## 6. Theme mode, accent, high contrast and the 外观 page (PR 4)

PR 4 builds the design of `pr4-sketch-v3.md` as the owner approved it, every owner question at its recommended
option: Q5 (b), the other fourteen (a).

| Part | Where | What |
| --- | --- | --- |
| The palette | `ft-prefs-core/src/palette.rs` | Pure, integers only. `Palette::resolve(mode, accent, system)` gives every colour the program draws. High contrast first: the system's single pair for every text role, the highlight pair for the selection, `gray_text` only for disabled items (Q14 a). Otherwise the shade (`跟随系统` follows the system, `浅色` and `深色` do not), 01's colours for it, and the accent adjusted to meet 4.5:1 on the background, filling the selection (Q1 a) with black or white text on it. |
| The contrast | `palette.rs` | A table of each channel's linear value sums them with WCAG's weights and compares a ratio by cross-multiplying, so no result depends on floating point. `adjust` blends the colour toward black or white, whichever reaches more contrast on the background, by the least step out of 256 that meets 4.5:1 (a binary search). K-404: #FFFFFF on light is drawn #767676, #000000 on dark #878787. |
| Presets | `ft-prefs-core/src/prefs.rs`, `palette.rs` | Eight names: `blue` (01's accent, the default), `teal`, `green`, `purple`, `pink`, `red`, `orange`, `graphite`, each a light and a dark colour that meets 4.5:1 unadjusted; shown as 蓝色 青色 绿色 紫色 粉色 红色 橙色 石墨. A custom colour is stored as typed and adjusted only when drawn. |
| The reader | `ft-launcher-win/src/theme.rs` | `theme::system()` is the one reader of the system's look: 01's registry value for the mode, re-read at `WM_SETTINGCHANGE` (Q5 b), `SPI_GETHIGHCONTRAST` and `GetSysColor` for high contrast. It lives in `mod real`, which a desktop-tests build does not compile; such a build reads a stand-in that `WM_TEST_LOOK` sets. The settings window's own high-contrast read is gone: it takes the bit the app resolved. |
| One repaint path | `app.rs` (`refresh_palette`) | Every change reaches every window by one path: an edit on 外观, a hand edit of `preferences.json`, the system's messages (`WM_SETTINGCHANGE`, `WM_SYSCOLORCHANGE`, `WM_THEMECHANGED`) and the test seam. It reads the system once, resolves, updates the 外观 page, and only when the palette changed repaints the input window and the history, the settings window and its title bar, an open prompt and the notice, ends a tracked menu and closes 03's window info. |
| Menus | `dialogs.rs` | Every popup menu of ours is owner-drawn from one snapshot of the palette, three fonts and a brush taken when it opens, at the DPI of the monitor that holds it. An entry has a glyph before its label where it has one, and lines part the groups. The selected item has a rounded tint of the text colour under it, in high contrast the selected pair; the default item is bold, a label's key after a tab is right-aligned, separators are lines and cannot be selected. Each item's data starts with `MSAAMENUINFO`, so a screen reader reads its label. A change of the look while a menu is tracked ends it (`EndMenu`); the next one opens in the new look. The window of the menu is the system's: `menu_frame.rs` asks DWM for round corners and a border in the palette's colour, and paints the ring inside it in the menu's background. |
| Prompts | `dialogs.rs` | The alias prompt and the clear dialog answer `WM_CTLCOLOR*` and paint their background in the palette; an open one is redrawn when the palette changes. The clear dialog's classic push buttons and its check box's square stay light. By the owner's ruling the clear dialog is 400 DIP wide instead of 02's 380, so its sentence is not cut; no other part of it changes. |
| The 外观 page | `settings/appearance.rs`, `settings/mod.rs`, `settings/controls.rs` | The third page (Q12): 主题模式 (跟随系统 / 浅色 / 深色), 主题色 (the eight presets and 自定义, each row with a square in the colour drawn; while a preset is chosen, 自定义's square shows the colour choosing it would apply, the last custom colour of this opening or else the preset's colour, drawn adjusted like the other rows), 自定义颜色 with its field and 选择颜色…, then a reason line, the adjusted note and the high-contrast line. In two columns the note is a row of its own across the page under the field's block, so it stands on one line with any colour, and the high-contrast line beside that block has three lines; in one column they follow the reason line in the column. List edits apply at once. The field follows PR 2's fields: it commits at Enter, by a commit posted when it loses the focus, and at a page switch, a list edit, close and 选择颜色… when its text is still uncommitted; Esc puts back the value in effect. The button is owner-drawn from the palette's pairs. Since 2026-12-26 it has 固定区样式 too (托盘 / 简洁 / 焦点, `Prefs.pin_look`, kept as `pin_look` in `preferences.json`; `docs/01-launcher/design.md`, section 4), with a line that says what the chosen one is; it applies at once, as the lists above it do. |
| 输入窗宽度, on the 外观 page (2026-12-31, the owner's request) | `ft-prefs-core/src/prefs.rs`, `ft-launcher-core/src/{settings,placement,session}.rs` | `Prefs.launcher_width`: `narrow` (窄, 640), `medium` (适中, 760, the default for everyone) or `wide` (宽, 860, as in 0.20.0), in units at 100 %. The spec names no width of the window. The session is told as of 固定区样式 (`Event::WidthChanged`): a shown window takes it at once, and it goes to the middle of its screen across, also where the person had put it somewhere else, for a window that grows at its right side alone stands crooked (the owner's decision of 2027-01-01); how high it was put stays. The remembered place changes with it. A width that is there at the start of the program is no change and moves nothing. As the settings and the input window are never in sight together, the page draws the window over the options, to scale, over a dashed outline of the widest (`Sketch::Wide`, `ft-ui/src/centre/sketch.rs`). The place of a previewed file and the height of an extension's panel follow it; a large panel keeps its own width |
| 动画帧率, on the 外观 page (2026-12-30, the owner's request) | `ft-prefs-core/src/prefs.rs`, `ft-ui/src/pace.rs` | `Prefs.frame_rate`: `screen` (极致, as many as the screen shows, the default for everyone), `60` (平衡) or `30` (省电). On a 60 Hz screen the first two are the same. The two limits are the pace nearest to them that the screen shows evenly (71 and 28 at 143 Hz), and right between two always the higher pace (90 at 90 Hz), so that a movement does not stutter. Everything that moves in the windows of this program goes through `pace`; typing and what a window draws because its contents changed do not. It takes effect with the next picture. The page measures what a choice costs once it is made, or on 测量 (`centre/cost.rs`): for two seconds, after a moment that is not counted, the button's ring goes round, and the pictures the settings window drew and the processor time this process took are counted. The share is that of all processors, as Task Manager counts it; the share of the graphics card is that of its busiest part, from the system's `GPU Engine` counters (`centre/graphics.rs`), and is left out where there are none. What the desktop itself draws for the window is in neither. The results stay until the program ends, and fewer than 10 pictures (a hidden window) say that nothing was measured. The windows of plug-ins that are programs of their own, the screenshot one among them, have their own pace |
| The colour dialog | `dialogs.rs` | `ChooseColorW`, full, starting on the field's colour; the custom colours made in it last until the program ends. While it is open the summon hotkey, the history hotkey, a second start and the tray do nothing and each logs one line (Q15 a). Its own look is the system's (Q6). |

### 6.1 Choices and their reasons

- **One reader, compiled out of the tests.** No test reads or changes the machine's look. The release proof kept with
  the plans checks that the release imports `ChooseColorW` and `GetSysColor` and holds the reader's two UTF-16 strings
  (the registry path and `AppsUseLightTheme`), and that the desktop-tests build holds none of them. It cannot see the
  reader's high-contrast read (`SPI_GETHIGHCONTRAST` goes through `SystemParametersInfoW`, imported for the work area
  too); there the evidence is the `cfg` on `mod real`.
- **The mode through 01's registry value (Q5 b).** The documented route (`UISettings`) needs the Windows Runtime on the
  UI thread, a sealed change to initialise it, and costs about half a megabyte of private bytes at rest. The registry
  value and `WM_SETTINGCHANGE` are named on no Microsoft page for this; hand check 1 is their proof.
- **High contrast maps to one pair (Q14 a).** The high contrast parameter page says to "Map all colors to a single
  pair of foreground and background colors" and to read the parameter "During initialization and when processing
  WM_SYSCOLORCHANGE messages". Second lines, the chip and frames are the window pair; `gray_text` is kept for disabled
  menu items. A system pair that falls short of 4.5:1 is used as it is. The settings are kept and the page stays
  usable: an edit saves and applies once high contrast is off.
- **Edits against the values they were made on.** An edit carries the theme and accent it was made on: the rows shown
  for a list, the values when the dialog opened for the picker, the values at the first keystroke for typed text. If
  `preferences.json` changed either of them first, nothing is written and the page says 设置已被文件更改，请重试。. A change
  of the system alone (the shade, high contrast) is not a conflict.
- **A refused colour holds the close.** Text that is not a colour is refused with `「…」不是颜色，请填 #RRGGBB 形式的颜色`
  (or the empty form); the field shows the value in effect, the reason is scrolled into view with the field, and the
  close or the page switch waits, as for the number fields. The field follows PR 2's fields exactly: leaving it marks
  the text and posts the commit, which runs for text still marked. A page switch, a list edit, the close and 选择颜色…
  commit text still uncommitted first. So a control that acts inside its button-down message (the page list, the two
  lists) holds that first attempt with the reason and the next one goes through, while 选择颜色…, which acts at its
  release, finds the text already committed: refused, the reason stays on the page and the dialog opens on the colour
  in effect; valid, saved, and the dialog opens on it. A cut insertion (`EN_MAXTEXT`) is refused whatever is left.
  Typed text left at exit is dropped and the log names `CustomColour`, never the text.
- **A list edit after typed text.** The list's edit is made on the rows shown when the row was chosen. The typed text
  goes first: a refusal holds the choice; a typed colour that is not applied (a file change, a failed save) stops the
  choice and its reason stays; only a typed colour applied moves the values the list's edit is made on. An edit equal
  to the value then stored is skipped, so 自定义 chosen after a typed colour saves once.
- **自定义 remembers the last custom colour of this opening.** Choosing 自定义 in the list applies the last custom
  colour stored or applied since the window opened, else the colour chosen now.
- **Menus end on a change of the look.** `EndMenu` "Ends the calling thread's active menu." Our menus are tracked on
  the UI thread, where the repaint runs, so no menu is drawn in two looks.

### 6.2 Limits

- **The scroll bar and the frame.** The page host's scroll bar is drawn by the system and stays light. The title bar
  takes `DWMWA_USE_IMMERSIVE_DARK_MODE`, supported "starting with Windows 11 Build 22000"; whether it is dark with
  深色 on a light system is hand check 9 (the caption-colour route is decided after it).
- **Classic parts of the clear dialog.** Its push buttons and its check box's square and focus rectangle stay light
  (Q8); PR 9 rewrites that dialog.
- **The colour dialog is light in 深色** (Q6), and the edit controls' own context menus and the system menu are the
  system's.
- **Two tests rest on behaviour no page states:** that the store's message reaches the window while a menu's loop
  runs, and that the grid check accepts the item menu's window for a capture. Each prints one `PR4-OPEN-CLAIM` line
  naming what it sampled. The menu test decides on one complete state at the end of its wait. No menu and the dark
  palette: it checks the one `EndMenu` by the palette path. The menu still listed in the dark palette: it waits once
  more for the menu to end and then checks the same, and fails if the menu stays. The menu still listed in the light
  palette is the claim path: the test sends Esc, waits for the menu to go and requires the dark palette; `menu_ended`
  unchanged passes with a `not seen` line, exactly one more passes with a `late` line and the `(done)` log line (the
  palette path ended the menu before Esc did), any other count fails. The menu gone in the light palette fails. When
  the capture is not accepted, the item menu's colours are checked only by hand check 6.
- **The order of a click's notifications is a hand check.** That a list box notifies its selection inside the
  button-down message, before a message posted during that message is read, is on no Microsoft page read. Hand check
  11 watches for it: a page switched at the first click with refused text means the other order.
- **The note in the smallest window.** At 144 DPI, in a client area 480 DIP wide with the scroll bar (one column), a
  custom colour such as `#DB0DAE` gives a note 420 px wide in a control of 418 px: it takes two lines, both inside its
  two-line control, so nothing is cut. At the default size and in any window of two columns, at 96 to 192 DPI, the
  note stands on one line.
- **A hand edit and a 外观 save that collide.** The store's watch reads a changed file after a 200 ms settle time;
  a 外观 save inside that window can replace a hand edit not yet read. This is PR 1's accepted limit: when a hand
  edit and a program save collide within a very short time, which one wins is not promised and the loser gets no
  notice.
- **Signal to path is a hand check.** The input window and the history hide when they lose the activation, so the
  desktop tests prove the path to a shown window through the test seam, and the owner's hand checks prove that the
  system's own change reaches the path.

## 7. The hotkey table, the recorder and the 快捷键 page (PR 5)

PR 5 builds the design of `pr5-sketch-v7.md` as the owner approved it, every owner question at its recommended option
(a). No crate, `windows` feature, hook, thread or timer is added.

| Part | Where | What |
| --- | --- | --- |
| The table | `ft-prefs-core/src/table.rs` | Pure. Each slot (呼出, 剪贴板历史) has a stored value and a status, `Registered(id)` or `Unavailable(Form, Taken or SameAs)`. Every registration and release goes through it, so SAFE-402 is a property of one type. Ids come from a counter, never 0 and never above 0xBFFF. A change registers the new value under a fresh id before anything is saved, releases the new id if the save is refused, and releases the old id last, so there is no moment when neither works (REQ-416). An id whose release fails is kept aside, owned by no row, released again at the next change or hand edit and at 退出, and logged once with the system's code; the log does not call it released. After 退出 (`release_all`) the table registers nothing. |
| The recorder | `ft-prefs-core/src/recorder.rs` | Pure, a phase and one modifier state (sketch 3.1). Each key message comes with the modifier state of that message (`GetKeyState`, read while it is handled), so no set of keys seen down is kept and a lost or renamed key-up cannot wedge it. A combination is taken at the first key-up after a main key went down. Esc cancels, Tab leaves, Enter starts over, a second main key is refused, Shift alone is refused as modifiers only. A key-down a row holds is marked `ours` and changes nothing; our own `WM_HOTKEY` is that press. |
| Key names | `ft-prefs-core/src/keyname.rs`, `ft-launcher-win/src/hotkeys.rs` | The name every text gives a hotkey. An OEM key shows the current layout's character, read from the UI thread's layout when the name is made (Q4 a); a later key that repeats an earlier key's character keeps `0x..`. |
| The system side | `ft-launcher-win/src/hotkeys.rs` | `RegisterHotKey` with `MOD_NOREPEAT` and `UnregisterHotKey` on the launcher's window, the modifier state of a key message, `ImmGetVirtualKey` for an input method's key-down, `WM_HOTKEY`'s combination, and the field's input context removed (`ImmAssociateContext` with none). |
| The hub | `app.rs` (`hotkeys_apply`) | One edit of the page against the value the page showed and the store's generation, as `appearance_apply`: drain, change under the generation, and on a Stale answer drain again and retry once if the slot still stores what the page showed. A Record during whose drains a hand edit changed a row is dropped, and nothing is saved, registered or armed. The summon's session gets `SettingsChanged` with its own save dropped (`dispatch_saved`), since the guarded save already queued the value; the history's settings go to 02's engine and session as a hand edit's do. |
| Hand edits and 01's session | `app.rs` (`adopt`, `announce`) | A value the file now holds is adopted by the table (the file wins, REQ-416 ③): stored whatever becomes of it, the old id released once the new one is held or cannot be. A value equal to the other slot's is refused and the earlier one kept, as 02's REQ-249 did. 01's `RegisterHotkey` effect is an adoption, so a page change's echo does nothing. Today's log lines and session events are kept as they were. |
| Presses | `app.rs` (`on_hotkey`) | The colour-dialog rule first, as before; then `WM_HOTKEY`'s id and combination are checked against the table, and an unknown, negative, released or mismatched message is dropped with one log line. While a field records and no nested loop of ours runs, the combination is that field's result; otherwise the slot summons as before. |
| The notices' entry | `app.rs`, `ft-prefs-core/src/linked_notice.rs` | The five hotkey notices say `点击此提示，打开设置…` (Q6 a), and a click on one opens the settings window on 快捷键. Whether a notice carries the entry is a flag set with its text at each placement and carried through a held join, never a search of the text. While a nested loop of ours runs or the colour dialog is open, the click hides the notice, writes `notice: clicked while a dialog is open; nothing opened` and opens nothing. |
| The 快捷键 page | `settings/hotkeys.rs`, `settings/mod.rs`, `settings/controls.rs` | The fourth page: a hint line, then for each slot a label, the field, 恢复默认 and a reason line. The field is an owner-drawn push button framed in the accent while it records. Its window text carries the label, the value and the line under it, so a screen reader reads a reason as it appears; the field draws only the value or the prompt. Enter or a click arms it; 恢复默认 applies Alt+Space or Alt+Shift+V through the same change (in desktop-test builds Ctrl+Alt+Shift+F16 and F17). A refusal keeps the field recording (Q1 a) and says why. |
| Retries | `app.rs` (`retry_unavailable`), `settings/mod.rs` | A row the system refused is tried again without a timer (Q3 a): on entering the page, when the window becomes active again on it, when the same combination is recorded, at each opening of the settings window and at a second start. `Form` and `SameAs` rows are not retried, since only a new value fixes them. |

### 7.1 Choices and their reasons

- **Register before save, release last.** The order makes "没有哪一刻新旧都不可用" (REQ-416) hold by construction, and every
  refusal leaves the row as it was. The only time both ids are held is between the new registration and the old
  release.
- **No hook to record.** A low-level keyboard hook would see combinations another program holds, but it is a system-wide filter
  in the input path of every program. The recorder works from the key messages that reach the field and from our own
  `WM_HOTKEY`; what that costs is section 7.2's first list. Since 2026-12-23 the program does have such a hook for one
  other purpose, off until the person asks for it (section 7.3), so the release proof kept with the plans that neither
  build imports `SetWindowsHookExW` holds for `ft-screenshot.exe` only.
- **The modifier state of each message.** "An application calls GetKeyState in response to a keyboard-input message.
  This function retrieves the state of the key when the input message was generated." So a modifier held before the
  field was armed counts, and two Shift keys are one Shift. The recorder remembers no key from one message to the
  next.
- **Taken at the first key-up.** REQ-414's "按下组合键并松开即录入" is read as the first key-up after a main key went down,
  with the modifiers held as it went down, which is when `RegisterHotKey` matches too. It does not wait for every key
  to be up, so a lost key-up cannot hold it back.
- **Our own hotkeys reach the field through `WM_HOTKEY`.** For a combination this program holds the system posts
  `WM_HOTKEY` to the launcher's window, and no page says whether the focus window still gets the key messages. The
  press goes to the recording field only after the table checked it, so K-407 (the history field given the summon's
  combination) is refused as `已被呼出快捷键占用` and the summon does not run. A key-down a row holds is marked `ours` and
  swallowed, whichever of the two arrives first.
- **Esc, Tab and two main keys (Q7 a, Q2 a, Q8 a).** Esc cancels whatever is held; Tab and Shift+Tab leave the field
  unless Ctrl, Alt or Win is held; a second main key before any key-up is refused with `只能有一个主键。`. Our own hotkey
  obeys the same rules.
- **The file wins (REQ-416 ③, Q1 a).** A hand edit that changes a row ends a recording, drops a Record still in the hub,
  and the page shows the rows as the file has them; the person arms the field again.
- **Win chords are accepted (Q5 a)**, as REQ-414 lists Win among the modifiers. One the system holds fails as taken or
  never reaches the field.
- **A notice's click is the entry (Q6 a).** The notice is a text-only window that never activates, so the click on it
  is the entry. Whether the settings window then takes the foreground is not settled by any page: `SetForegroundWindow`
  needs, among others, that "The calling process received the last input event", and a click on a window that never
  activates may not count. If it is refused, the window still opens on 快捷键 and the system flashes its taskbar button.
- **Defaults outside the tests' reach.** Desktop-test builds restore Ctrl+Alt+Shift+F16 and F17, so no test registers
  Alt+Space or Alt+Shift+V; a unit test compiled only without the feature pins the release targets to `Hotkey::DEFAULT`
  and `ClipSettings::HOTKEY`. The desktop-test build's registrar also answers those two exact combinations "already
  registered" (1409) before any system call, so no path of a test (a record, a hand edit, a start on a reset
  `clipboard.json`) can register the person's own hotkeys; the release build has no such answer, which a unit test pair
  gated on the feature shows. K-429, which holds Alt+Shift+V itself, gets the same taken notice either way.
- **Line heights from the texts.** The hint and each reason line are as high as the longest text they can show needs
  at the column's width: lines counted with each advance at an estimate of the page's font with a margin (one em for a
  CJK character; 9 DIP for an ASCII one, above the 7.7 to 8 DIP average measured for hotkey names, though not an upper
  bound for every ASCII character, a `W` being about 15 DIP), plus one line of margin. A reason line
  can show `只按了修饰键…`, which takes four lines in a column of 240 to 256 DIP. 恢复默认 is 80 DIP wide, so the field
  holds the prompt and a name such as `Ctrl+Alt+Shift+F16` at the default size.
- **PR 2's unguarded save stays as it is (the owner's ruling).** The 输入窗 page's one save of a launcher value has no
  generation check, so a hand edit accepted between its drain and its save can be written over until the next drain
  queues it again. PR 5's own path does not have this, since its one save is the guarded one and the echo's save is
  dropped. The sealed path is left until a PR that changes it anyway.

### 7.3 Taking the summon hotkey back (2026-12-23)

The owner's request: another program that registered Alt+Space first should not keep it. `RegisterHotKey` fails for a
combination another program registered, so the switch 被其他程序占用时抢回 on 快捷键 (`take_back_summon`, off by
default) uses a low-level keyboard hook (`takeback.rs`).

**Against a hook of the other program (2026-12-26).** The owner reported a program that keeps Alt+Space with the switch on.
Until then the hook was in only while the registration was refused. A program that takes the combination by a hook of its own
registers nothing: the registration here succeeds, the page says nothing, and the press never comes. So the hook is in for as
long as the switch is on, and it goes in again each time a modifier of the combination goes down. The system asks the
hook put in last first, so this one is the first when the main key comes, however late the other program put its own in. It
goes in before the hook answers for the modifier, so that a main key right after it is not missed; the older one goes after.

- **What it sees and keeps.** For this switch (7.4 has the other uses) the hook exists only while the switch is on and the summon's row is held here or refused as taken
  (at start or on its return, with ERROR_HOTKEY_ALREADY_REGISTERED; any other error keeps its notice); it goes while the row is
  left to the program in front. A press it keeps never becomes the registered hotkey's message, so one press is one summon.
  It compares each key with that one combination, swallows the main key's press and its release when they match,
  and passes everything else on at once. Nothing is stored, counted or logged about any other key.
- **Its own thread.** The system calls the hook on the thread that set it and drops a hook that answers late
  (LowLevelKeyboardProc's page), so the hook has a thread with nothing else to do, and is set again every minute and
  at each press of a modifier of the combination.
  Told to end, it takes nothing more and goes once every key it kept is up, so no program gets the repeats or the
  release of a press it never saw.
- **The foreground.** A process may take the foreground when it received the last input event (SetForegroundWindow's
  page). A swallowed key was received by nobody, so the hook posts a message, and the launcher then registers a key no
  keyboard has (the first free of F24 to F13, with the modifiers that are down), presses it with `SendInput`, gives it
  back as its hotkey message arrives, and summons. The hotkey is held only for that moment, so a program that uses such
  a key keeps it, and the hook stops the key when a modifier went up meanwhile, so no program gets it. When none can be registered, or none arrives in 200 ms, the launcher summons all the same, perhaps
  behind the window in front.
- **The gates stay.** 免打扰 and the no-summon list are asked before anything is swallowed: where they say no, the key
  goes to the program in front, as REQ-420 and REQ-421 ask.
- **What it cannot do.** Another program's hook still comes first for a combination without a modifier, when it keeps the
  modifier's press too, or when it is put in again at the same press as this one. The keys typed into a window of a program run as administrator do not reach the hook of one that
  is not; the page says so.
- Test builds take back only their own test hotkey, never Alt+Space.

### 7.4 A tap of the Win key (REQ-440, REQ-441; 2026-12-27)

The switch 单按 Win 键呼出 (`win_tap_summon`, off by default) makes a tap of either Win key what the summon hotkey is.
`RegisterHotKey` has no form for Win alone, so it uses the hook of 7.3 (`takeback.rs`, `KeyHook`), which is now in while either
switch is on. `wintap.rs` holds the two decisions, both without a call to the system: which release ends a tap, and what a
tap comes to.

- **The press passes, the release is judged.** Win goes down for every program as it came, so Win+E and the others are
  the system's as before. A tap is a press with no other modifier down and no other key pressed before the release. When
  the release was missed (Win+L: the lock screen gets it), a press after 1.5 s without a repeat is a new one, and at once
  when the system has the key as up.
- **How Start stays closed.** The system opens Start at a release of Win with no other key since the press. The hook keeps that
  release and, before it answers, puts three events in with one `SendInput`: a key that no keyboard has and the
  Virtual-Key Codes table leaves unassigned (0x97), down and up, and then the same release. No page of Microsoft's says that this keeps
  Start closed; the desktop tests of K-435 and K-439 check it. It is not 0xE8, which is unassigned too:
  another program that uses the Win key answered that one and kept Start closed at the next tap, even with FinalTools gone. When `SendInput` puts in fewer, the release that came
  goes on, so that Win is never left down; Start then opens.
- **What becomes of a tap is asked at the tap.** The hook keeps every tap while the switch is on and tells the launcher, which has
  the guard evaluate then: a program may have come to the front, or left full screen, with no evaluation since the last one.
  - Nothing in the way: the summon. The way from there is 7.3's: the relay key for the foreground, the guard asked once more, then
    the summon. Where it says no this time, the tap is asked about again.
  - Over a full-screen program, what 全屏时单按 Win 键 says (`fullscreen_win_tap`: `start_menu`, the default, or `nothing`). Over a
    program on the do-not-summon list alone, Start. Full screen comes first when both hold.
  - Where it is Start's, the tap is given back, as a press and release of Win that the hook lets by. When the system takes the press
    alone, the release is put in again by itself. It is not given back while a modifier is down again; whether Win is, the hook
    says, since the system may not have worked off the release of the tap yet, and the hook
    asks itself once more as the tap comes by, so that a Win key pressed meanwhile is never let go.
    For that a hook told to end stays 3 s after the last tap it kept, keeping nothing more, and a tap is given back within 2 s or not at all;
    each is told with its own time. A Ctrl, Alt or Shift that went down meanwhile stops the tap there as well.
  - Where the program in front cannot be told (7.3's unsettled read), nothing comes of the tap, as of the summon hotkey.
- **Off is off at once.** Whether taps are kept is one value the hook reads at the release. Dropping the hook sets it to no
  before the hook's thread has ended, and a process that ends takes its hooks with it. A tap kept just before is given back,
  also one that is on its way to the summon, whether the hook goes or stays for 抢回呼出快捷键. A press that joins one on its
  way leaves it what it is, and each counts only while its own switch is on.
- **What it keeps.** Of the keys, one thing: the Win key that is down, when it was last pressed or repeated, and whether another key came since.
  It does not keep which. Nothing is stored or logged.
- **While a field records** the hook is in with either switch off as well, and a tap does nothing, nor is the launcher told of it, which could come after the recording: Start would take the
  foreground and end the recording before the field could say what REQ-414 asks. Win alone in the summon's field names the
  switch; in any other field it is the line for modifiers alone. The field knows a tap by the
  key the hook puts in before its release, which comes to the field in its place among the others. It cannot tell by itself: a main
  key that another program registered never reaches it, and the line for modifiers alone is the one that names that case.
- **What it cannot do.** The keys typed into a window of a program run as administrator do not reach the hook, so there a tap opens Start;
  the page says so for both settings.

### 7.2 Limits

**A recorder without a hook.** These are the system's or the keyboard's, and the page cannot change them.
1. A combination another program or the system holds is matched by the system first. When the main key's key-down
   does not reach the field, the field shows the modifiers-only line, whose second sentence names this case, for a
   combination with modifiers, and nothing at all for a function key alone.
2. The system's own shortcuts cannot be recorded: Win+L, Ctrl+Alt+Delete, Alt+Tab, Ctrl+Alt+Tab, Alt+Esc, Ctrl+Esc,
   Ctrl+Shift+Esc, Alt+PrtScn, and the input-method and layout switches Ctrl+Space, Win+Space and Ctrl+Shift. Win with
   a key is reserved for Windows, and many such combinations are in use.
3. Win alone would open Start, which takes the foreground and ends the recording. The hook of 7.4 keeps Start closed while a
   field records; where the hook could not be put in, Start opens and the recording ends.
4. PrintScreen captures to the clipboard. If its key-down reaches the field it is taken like any key, and PrintScreen
   alone is refused by the form; if not, the field shows the modifiers-only line with Ctrl held, or nothing.
5. Fn is handled by the keyboard and never arrives as a virtual key.
6. On the numeric pad with NumLock off, or with Shift held while it is on, its keys arrive as the editing keys, and
   Num 5 as `Clear`.
7. Ctrl+Pause arrives as `Break`, and Ctrl+NumLock as `Pause`.
8. On layouts where right Alt is AltGr, it arrives as Ctrl+Alt, so it records as Ctrl+Alt.

**Orders of key messages.** In each, no old hotkey is released on a change that did not succeed, nothing is saved
whose main key was not pressed in that gesture (judged on the messages that reach the window), and Esc ends every
state. Three properties over random sequences hold these on the page over the table and a fake system.
1. A modifier of the chord let go just before the chord, its key-up still queued: the modifiers-only line where in
   order the table's reason would stay, and the chord saves nothing. A main key pressed after the tap and before the
   chord's main key, overtaken with it, starts an attempt and is saved after the table's reason (Ctrl+K after the
   summon's Ctrl+F5). After our own Shift+Tab left the field, its Tab key-down, if delivered, goes to the dialog
   manager and the focus moves one more control back.
2. A modifier of our own hotkey, held since before the click that armed the field, whose key-up is retrieved before
   that hotkey's notification: the modifiers-only line, then the table's reason; the next attempt is swallowed until
   that modifier's last key-up.
3. A main key whose key-down our own hotkey with a modifier overtook: the table's reason where in order two main keys
   would be refused, and the chord saves nothing. When a tapped modifier's queued key-up ended the drain first, the
   overtaken key is saved after the reason (limit 1).
4. A main key pressed while our own hotkey's modifiers are still held after its result: nothing; the field records
   again once the modifiers are let go.
5. A main key whose key-down our own hotkey with no modifier overtook: that key, which the person pressed, is saved
   where in order two main keys would be refused.
6. A hand edit that ends a recording while no key is held, then a chord with a modifier: that first chord does nothing
   in the settings window, unless a plain key came first.
7. A main key whose key-up never reaches the window while the field keeps the focus: nothing at that moment; the
   combination is saved at the next key-up that does arrive, and Esc before it cancels.

**What stays the system's.** Whether a killed process's hotkeys are freed at once is the system's: only the registering
thread frees a hotkey, and a killed process runs no clean-up. A process that ends between a registration and the old
release holds both until it exits, and the file still holds the old value (or the new one, if the save came first),
which the next start uses. At the end of a session the process ends without closing the table: the system frees its
hotkeys when the process ends, and `WM_ENDSESSION` keeps PR 3's bounded save alone. Whether a click on the notice lets the settings window take the foreground is the system's
decision. The name of an OEM key follows the layout of the program's own UI thread, which can differ from the layout of
the program the person types in, and a page already shown re-reads names at its next refresh, not on a layout change.

**Other limits.**
- A notice clicked after its 8 s is gone; the second start, which the summon-taken notice names, is the other way in.
- No longest start notice is claimed. The largest case computed is 537 characters, under these assumptions: kept names
  of ten-digit seconds with no `-n` suffix (given only to a second set-aside in the same second), and the longest key
  names of `keyname`. In it, all five files are set aside; `settings.json` and `clipboard.json` are replaced before the
  start cutoff, with the distinct taken hotkeys `Ctrl+Alt+Shift+Win+PrintScreen` and `Ctrl+Alt+Shift+Win+ScrollLock`;
  and the other three run their defaults. It measures about 780 px high at 150 %. A desktop test places a
  384-character joined notice with the link sentence in two parts and keeps a capture of it. It measures the
  537-character text, its report part from `report_notice`, against the same window and work area, the 24 DIP bottom
  offset included. A notice higher than its work area is not clamped: its top is put at the work area's bottom less
  its height less 24 DIP, so its first lines would lie above the work area. The notice has a border, so its paint
  rectangle is 2 px lower than the text, as in PR 1's test; the arithmetic cannot see those 2 px, and the capture is
  the evidence.
- A name of 30 characters, such as `Ctrl+Alt+Shift+Win+PrintScreen`, is wider than the field at the default size and
  ends in an ellipsis there; the window text and the reason line carry it whole.
- The settings window's destruction ends a recording on every path, a close already in progress too, and clears the
  page's state, so no key or `WM_HOTKEY` is routed to a window that is gone.
- The guard that keeps a press from a recording field while a nested loop of ours runs cannot be reached on the
  desktop, since entering any such loop ends the recording first (a focus loss, a deactivation, the window's move,
  size or menu loop); a unit test covers its decision and a hand check its wiring.

## 8. The command overview, disabling, aliases and user items on the 指令 page (PR 7)

PR 7 adds the 指令 page (REQ-424 to REQ-427; eighth in the final order, section 13), and the disabled set's effect on
01's session. No crate, `windows` feature, hook or timer is added. One short-lived thread checks the paths before
移除全部失效项 removes anything.

| Part | Where | What |
| --- | --- | --- |
| The disabled filter | `ft-launcher-core/src/session.rs` | `Event::DisabledEntries` carries `preferences.json`'s 停用的条目 at start and at each change of the file, and refreshes only if the set changed. A disabled entry is in no result, no pinned and no recent area; a menu or row shown before the change opens nothing. Nothing of it is deleted, so enabling it shows it where it was (K-419). `Session::disabled(key)` answers for an entry and a named action alike (an action through 03's `actions.json`), for PR 8's command hotkeys. |
| D4 | `ft-launcher-core/src/user.rs` | `check_alias`, `add_alias`, `set_aliases` and the new `rename_alias` compare aliases folded as REQ-41 folds a query: case, full-width letters and digits, white space at both ends. An alias added, renamed or set from now on is refused or dropped when it equals another alias of the same entry after folding; different entries may share one. Aliases already in a file are loaded as they are (8.2). `Command::RenameAlias` replaces an alias in its place. |
| The model | `ft-prefs-core/src/commands.rs` | Pure. The rows (system entries, user items, the named actions this build runs, the content actions), the category filter and the search with 01's matcher over the names and aliases, what each row allows (设置 is never disabled, a content action is never pinned or aliased, only a user item is removed), a row's full details, the alias list with its owners, and every text of the page. |
| The page | `ft-launcher-win/src/settings/commands.rs` | 查找 and the category list; the overview, an owner-drawn list of two lines a row; under it the selected row whole (名称, 类别 with its marks, 位置, 别名, 快捷键), wrapped; 固定 / 停用 / 移除 for the selected row, 添加文件… / 添加文件夹… / 移除全部失效项 for the list; the alias list with its field, 新增别名, 修改, 删除; one status line under each block. Files dropped on the page are added (`DragAcceptFiles` on the page host while the page shows). |
| The picker | `ft-launcher-win/src/dialogs.rs` (`pick_files`, `collect_picked`) | 添加文件… takes several files at once: 01's file dialog with `FOS_ALLOWMULTISELECT`, read through `GetResults`. The original 01 picker (`pick_path`) and its launcher caller are unchanged; the 指令 page calls `pick_files` for 添加文件… and `pick_path` for 添加文件夹…, so folders stay one per pick. |
| The hub | `app.rs` (`commands_apply`) | One edit of the page: pins, user items and aliases go to 01's session as its own commands; an entry's 停用 changes `preferences.json` and an action's changes `actions.json`, each under the store's generation as the other pages do; a removed user item leaves the disabled set too; the paths checked before 全部移除 go to 01's session as its own check does; `commands_live` gives the page the user items with the revision `dispatch` advances. The overview is read again after each edit and when the catalog, 01's user data or a settings file changes. |

### 8.1 Choices and their reasons

- **A filter, not a deletion.** REQ-425 says a disabled command is kept; the session leaves it out where it would show
  and keeps the pin, its place, the aliases and the usage history, so enabling it again is exact.
- **03's switch for actions.** A named or content action has one 停用 setting, `actions.json`'s `disabled`; the page
  writes that one, so 03's own settings and the page cannot disagree.
- **Confirm rows, not dialogs** (SAFE-404). 移除 and 移除全部失效项 open a row under the buttons with 取消 focused. No
  nested message loop is entered, so the tray, 退出 and the hotkeys need nothing new, and a held Enter lands on 取消.
- **Confirm rows act as they were shown; 全部移除 checks first.** 已失效 is 01's last check, which may be older than
  the row: a file can come back while the row is open. So 全部移除 asks again whether each named path exists, on a
  thread of its own (a path on a share may take long to answer, so a check on the UI thread at the click could not be
  bounded). The page's handlers step one pure state machine (`ft-prefs-core/src/bulk.rs`, `Flow`) through a small
  interface to the page (`World`), so the order below is the tested order:
  - **One revision, advanced where things change.** `app.rs` keeps one counter for the user items and what belongs to
    them, advanced in `dispatch`, in the same step as the change, before anything else runs: when 01's session
    answers an event with `SaveUserData` (every add, removal, re-add, pin, unpin, alias add, rename or removal, the
    usage history, from the page or the input window alike) or the event is a check that changes an item's 已失效
    mark (`advances`, `marks_change`). Nothing in 01's session changes: a test drives 01's own `Session` through
    random schedules of every command, the input window's menu, launches and their outcomes, checks and catalog
    replacements, and shows that no step changes the user data or a mark without advancing the revision.
  - **A row acts as it was shown.** Each confirm row carries what it names and the revision it was shown at. A click
    on its 移除 or 全部移除 goes to the flow before any answer is taken; if the revision or what the row names differs
    from the live state, the click removes nothing and the row is shown again with the live state, the focus on 取消 (这个条目有变化，请重新
    确认。 or 已失效的条目有变化，请重新确认。). No refresh or answer puts another row in place of an open one, so a click on
    移除 can never accept a 全部移除 row, nor the reverse.
  - **The decision reads the revision live; removal follows in the same step** (B1). When an answer is taken, the
    revision is read then and compared with the one the check started at. Only if they are equal and every confirmed
    path was found surely absent (`Path::try_exists` returned `Ok(false)`) are the confirmed keys removed, right then,
    with no refresh, answer or message in between; an open 移除 row for one of them closes in that same step. An error for any item removes nothing, and the status line counts
    the items that could not be checked. A moved revision removes nothing, and the 全部移除 row asks again with the live
    count; if another confirm row is open then, it stays and the status line says 确认期间自添条目有变化，未移除任何条目。.
  - **One check, and it always ends** (B2, B3). 移除全部失效项 while a check is pending opens no row and says so. The
    check ends when its answer is taken, when its thread cannot start, when the thread ends without an answer, and
    when the page goes (`dispose`). The thread sends its answer to a channel and posts a wake to the page host (three
    tries, 50 ms apart); every refresh and click of the page also takes a waiting answer. An empty wake changes
    nothing.
  The model's tests run random schedules over the person's steps, the thread's answers (absent, present, error) and
  its death, every kind of change, files coming and going, 01's checks, refreshes and disposal, and assert at every
  removal that a confirmation allows it. Two fault seams exist only in test builds (the thread held with its answer,
  one wake skipped), each with a signal in the test state, for the desktop tests.
- **The page lets go when it goes.** One function (`dispose`) drops the rows, the indexed names, the aliases, the
  confirm row, a pending check and the matcher's scratch. It runs when the page is switched away and when the window
  is destroyed (`WM_DESTROY`, before its children go), so a later refresh finds no page and sends nothing to a
  control that is gone. The page is registered only after its first fill, so a layout during its making never places
  the page before it.
- **Wrapped text, measured.** A row's two lines can cut a long name or path, so the selected row is also shown whole
  under the overview. A static control "left-aligns the text in the rectangle... Words that are longer than the width
  of the control are truncated" (SS_LEFT), so a long path would lose its end. The page breaks such text itself: each
  line ends after the last space, path separator or CJK character that fits (`GetTextExtentExPointW` in the label's
  font), else after the last character that fits, never between the two halves of a surrogate pair and always at least one whole character, so every line makes progress; a line that cannot be measured (the call fails) is kept whole, as the label would show it. The breaking is pure (`ft-prefs-core/src/wrap.rs`) and tested. Lines are joined by CR-LF ("A carriage return-line feed
  sequence also breaks the line", DT_WORDBREAK). Each wrapped label (the details, the status lines, the confirm
  question) gets the height DrawTextW measures for that text ("DrawText returns the height of the formatted text but
  does not draw the text", DT_CALCRECT), so a long name cannot push the warning out of its row.
- **Several files at once, no buffer.** The multiple-selection buffer form (`dir\0file1\0file2\0\0`) belongs to
  `GetOpenFileName`; 01's dialog is `IFileOpenDialog`, whose results are an `IShellItemArray`, read item by item, so
  there is no buffer to split or to size. FOS_ALLOWMULTISELECT: "Enables the user to select multiple items in the
  open dialog." "Note that when this flag is set, the IFileOpenDialog interface must be used to retrieve those
  items." GetResults: "This method can be used whether the selection consists of a single item or multiple items."
  "Show must return a success code for a result to be available to IFileOpenDialog::GetResults." Show's one listed
  error is HRESULT_FROM_WIN32(ERROR_CANCELLED): "The user closed the window by cancelling the operation." GetCount:
  "When this method returns, contains the number of items in the IShellItemArray." GetItemAt: "This function returns
  E_FAIL if the requested index is out of bounds of the IShellItemArray." The collection (`collect_picked`) is tested
  without a dialog: the count, an item without a readable path (left out and counted), an empty selection, a cancel,
  the same path twice (taken once, by 01's path identity).
- **Drops.** Of `iFile`: "If the value of this parameter is 0xFFFFFFFF, DragQueryFile returns a count of the files
  dropped." Of the return value: "If the index value is between zero and the total number of dropped files, and the
  lpszFile buffer address is NULL, the return value is the required size, in characters, of the buffer, not
  including the terminating null character." (Microsoft Learn, DragQueryFileW.) DragAcceptFiles says only that a
  window that calls it with TRUE "has identified itself as able to process the WM_DROPFILES message from File
  Manager". Every path of one drop is one add, so its status counts them together.

### 8.2 Limits

- **Old files with two spellings of one alias.** Before D4, 01 accepted `Foo` and `ＦＯＯ` as two aliases of one entry.
  A `userdata.json` written then is loaded as it is (01's loading and validation are sealed and unchanged): both
  show in the alias list and in the row, both find the entry, and neither is merged. The user can delete either on
  the page. A new alias equal to them after folding is refused, and a rename keeps the rule.
- The Microsoft pages do not say whether a drop on a child control reaches the window that accepted files; a real
  drag and a real multiple pick are the owner's hand checks, and the desktop tests add through the page's script seam.
- **A page that keeps saying 正在确认….** If a path's check never comes back (a network share that never answers),
  or its answer came but every wake failed and the page is left idle, the status line keeps saying
  正在确认这些条目是否仍然失效… and nothing is removed. In the second case any click or change on the page shows the
  result. In the first, 移除全部失效项 says 上一次的确认还没有结束，不能再次确认。切换到其他页面再回来，或重新打开设置，即可重新开始。;
  switching to another page and back, or closing and reopening settings, drops the check, and the person can try
  again. No time limit is added (the coordinator's ruling).
- The 绑定快捷键 button of REQ-425 comes with PR 8; this page shows the bound hotkeys.
- A usage change made in the input window while the page shows is seen at the page's next refresh.

## 9. 免打扰, the do-not-summon list and handing keys back (PR 6)

PR 6 builds the design of `pr6-sketch-v4.md` as the owner approved it (its boundary, 13.1 and 13.2, and Q1 to Q11 at
(a)). No crate or `windows` feature is added, and there is no keyboard hook.

| Part | Where | What |
| --- | --- | --- |
| The rule and the guard | `ft-prefs-core/src/dnd.rs` | Pure. `fullscreen(&Geometry, Rule)` (REQ-421, D14): not minimized or cloaked, the client area and the visible frame both cover the monitor, and not a maximized window with a caption or a sizing border. `Guard` decides each press and each evaluation from a settled read: the raw foreground, its facts, the raw foreground again, up to three tries. It keeps the window of the last settled reconcile, the pending request and the note of a dropped evaluation (`finish`). |
| Rows | `ft-prefs-core/src/table.rs` | `Status::Yielded`: released for the program in front, held again under a fresh id. `Why::Lost`: the return was refused, most often because another program took the combination meanwhile, but any refusal of the registration is Lost. `reconcile(wants, fresh_front, reg)` yields, returns and retries Lost rows, at most one try per row for each new foreground. |
| The system side | `ft-launcher-win/src/guard.rs` | Two out-of-context `SetWinEventHook` hooks: the foreground change, and location changes of the window in front, installed only while it matters. The callback posts one `WM_GUARD`; the evaluation runs in that message. The window's facts are its client area (`GetClientRect`, mapped to the screen), DWM's extended frame and cloak, the style bits, the monitor (`MonitorFromWindow`), and the program's file name, read with limited rights. |
| Presses | `app.rs` (`on_hotkey`) | After the colour-dialog veto and the table's check, a press is asked of the guard while anything is watched: a blocked one, or one whose read does not settle, shows nothing and leaves one evaluation on its way. With nothing watched it is delivered at once with no read. |
| The 免打扰 page | `settings/quiet.rs`, `settings/mod.rs`, `settings/page.rs` | The fifth page, after 快捷键 (section 13): the switch 全屏免打扰 with its note; 不呼出名单 with its note, the list (full names, horizontal scroll) and 移除; 程序文件名 with 加入; 从当前有窗口的程序中选择…; and a result line. Each add or removal goes to the hub as one guarded edit and saves `preferences.json` at once. |
| The named action | `ft-actions-core/src/registry.rs`, `ft-launcher-core/src/session.rs`, `app.rs` | 加入不呼出名单, 03's row before 退出: it hands the focus back to the window the input window came from, then lists that window's program. Each failure gets its own notice, and a failed run is not learned. |

### 9.1 The bar

What never happens (sketch 1.1; each item is held by a model property or a test):
- **N1 (SAFE-408).** A blocked press shows nothing, moves no focus and runs nothing; it writes one log line and leaves
  one evaluation on its way. A press whose read does not settle is dropped the same way.
- **N2.** Once nothing is pending, every row is registered when the foreground does not block its slot, yielded when
  it does, or unavailable when the system refused it. Every request has an evaluation on its way, and the queue ends.
- **N3.** No FinalTools window causes a release; this is decided by process.
- **N4 (REQ-423, SAFE-401).** The exempt paths are never blocked: a second start, the tray icon and its menu,
  operations in the shown input window, and 设置.
- **N5 to N7.** An event changes nothing by itself; a failure is never recorded as a success; PR 5's three "never"
  lines still hold.
- **N8.** After 退出 nothing registers and no hook is installed.
- **N9.** No hook is installed while nothing is watched.

`ft-prefs-core/tests/guard_props.rs` runs the model's simulator over the real types: three sweeps and their
schedules, which assert these rules after every step.

### 9.2 Choices and their reasons

- **A settled read, not a hook.** Event hooks never stop a key. The press check is what keeps SAFE-408 when an event is
  late or missing, and the hooks only move the rows so that the key reaches the program.
- **Location events of the window in front only, and only while they matter.** Run 4 measured the cost of a moving
  window in front at 8 to 17 ms/s of CPU, about 1 % of one core while a window is dragged. Idle and typing cost
  nothing measurable within the 15.6 ms resolution of the process times (Q8 a).
- **No appbar.** In run 3b, `ABN_FULLSCREENAPP` came in 10 of the 20 steps, and in each of them a window event had come
  first (the latest first event at 3.0 ms, the earliest `ABN_FULLSCREENAPP` at 4.4 ms).
- **A Lost row has a cause-neutral notice.** The system's refusal does not say who holds the combination.
- **Leaving the box adds nothing (Q11 a).** Only Enter in the box, or 加入 by click, Space or Enter, adds. Esc clears the
  box, and a page change, a close or 退出 discards it.
- **The test-only `--no-ime` covers the settings window (decisions.md item 26).** In a desktop-tests build started with
  `--no-ime`, every edit of the settings window has no input method: after each page is built, the page host's
  children are detached (`ImmAssociateContextEx` with `IACE_CHILDREN`, which does not reach children created later),
  so letters a test types reach the field as typed. A normal start never sets the flag and makes no call.

### 9.3 Limits, with the measured numbers

These were measured by the probe runs of 2026-12-17 (`pr6-probe-results.md` in the plans).
- **L1, around a switch.** With FinalTools idle, the release or registration came 2.08 ms (median; 4.10 max) after the
  switch, and in 240 switches no press was missed or leaked at any offset from 0 to 25 ms. With the UI thread busy, the
  gap is the busy time plus about 0.3 ms (50.3 ms at busy 50, 200.3 ms at busy 200). A press in that gap over a
  blocking program is swallowed (52 of 52 at each busy time); over an allowed program it goes to that program as a
  plain key (52 of 52, 69 of 69). Every read settled at the first try.
- **L2, a rival.** The return was refused with 1409 in 30 of 30 trials, and the rival got the press while it held the
  combination. The row came back at the first fresh foreground that wants it in 30 of 30, 1.87 ms median (2.33 max)
  after that switch began. A row is Lost for any refusal of the return, not only a rival's: the system's answer does
  not say why, so the notice names no cause.
- **L3, a change with no event.** Every geometry or style step raised a location event within 0.13 to 5.5 ms (median per
  step). Cloaking or uncloaking in place raises only `OBJECT_CLOAKED` / `OBJECT_UNCLOAKED`, which the hook does not
  take. Such a change is seen at the next event, switch or press. Leaving full screen in place with no event leaves
  the rows yielded until then (`k413_leaving_full_screen_in_place_with_no_trigger_is_a_named_limit` logs which case it
  saw). A released key cannot itself bring that evaluation: while a row is yielded its combination is not registered,
  so a press goes to the program in front and nothing asks the guard. An elevated window whose events do not arrive is
  the same case (P3).
- **L3, a Store app's identity found late (Q5).** A frame whose hosted process is not yet its child when the frame is
  read is judged with no program until the first successful identity read for a decision: the list does not match it
  until then. A press's own read can be that first read; a row is released only by a settled evaluation that sees the
  name.
- **Unreadable names.** A window whose program cannot be read never matches 不呼出名单, for as long as it runs. The
  full-screen rule does not need the program, so such a window in full screen still blocks when its geometry is read.
- **L5, a failed post.** An evaluation can be skipped, and the next event or press asks again. One failed re-ask after a
  stale drop, while a newer request is still queued, clears the pending bit; that queued request still runs
  (`a_failed_reask_after_a_stale_drop_leaves_the_queued_request_to_run`).
- **L6, a stuck release.** A release the system refuses keeps the row registered, guarded by N1 (the press check drops
  a press that should have gone to the program), and it is tried again at the next evaluation. An id set aside after a
  failed release in a change or an adoption stays registered until a later reconcile releases it.
- **L7, a hook that cannot be installed.** With no foreground hook nothing is released; presses are still read and
  checked, so SAFE-408 holds. A missing location hook narrows detection to foreground changes and presses (as L3). The
  install is tried again at the next evaluation; with no foreground hook that is a blocked press, a settings change or
  a table change.
- **A refused unhook.** When `UnhookWinEvent` fails, the hook is kept as unresolved and possibly live: its callback can
  still be called. Before close such a call can at most add an evaluation (it never changes a row by itself); after
  close it does nothing. The removal is tried again at each evaluation and at close. Its first refusal writes one
  `launcher.log` line.
- L4 is not used: the three accepted gaps are L1 to L3, and L5 to L7 are failures of system calls.
- **The owner's checks.** These stay with the owner: an elevated program (P3) and real programs and games (P4); two
  screens; 150 %; the tray menu really opened over a full-screen program; the pick menu looked at; K-412's and
  K-416's command-hotkey halves (after PR 8).

## 10. Command hotkeys, the target picker and the confirm-only step (PR 8)

PR 8 adds 指令快捷键 (REQ-417 to REQ-419) with D8 and the owner's D11 ruling, and the 指令 page's 绑定快捷键 (REQ-425).
No crate or `windows` feature is added, and there is no hook, thread or timer.

| Part | Where | What |
| --- | --- | --- |
| Rows | `ft-prefs-core/src/table.rs` | `Slot::Command(Binding)`: each command hotkey is a row of PR 5's table, registered, refused, retried, yielded and returned by the same code as the summon and history (`Class::Command` for PR 6). Order: summon, history, then the list's order. A row equal to a row ahead of it is `Unavailable(SameAs(that row))`, kept, and tried again when that row moves. New calls: `adopt_commands` (start, and every hand edit: the file wins), `add` (register, then save), `retarget`, `remove` (save, release, retry the rows that waited). |
| D11 | `table.rs`, `ft-prefs-core/src/bindings.rs` | The summon and history win. At start they are registered first. A hand edit (and PR 10's restore) of either to a value a command row holds takes it from that row: the row is released, marked `SameAs(Summon)` or `SameAs(History)`, keeps its setting and is shown 不可用. `bindings::clashes` is the pure check PR 10 calls. A change made on the page to another row's value is refused and names it (REQ-416 ①). |
| The event | `ft-launcher-core/src/session.rs` | `Event::CommandHotkey { key, hotkey, at }`, the effect of Enter on the target (REQ-418): a missing or disabled target gives `Notice::CommandTarget` (REQ-419); an entry launches; a named action runs; a hidden window is never hidden again, so 01's `hidden_at` and input retention are untouched. A confirm action opens the confirm-only state (D8), the window hidden or shown. |
| The press | `app.rs` (`on_hotkey`, `command_press`, `press_at`, `run_tool`) | After the colour-dialog veto, the table's check and PR 6's guard, a command row's press is dropped while a confirm step shows or the picker is live (rule C3). Otherwise it reads the window in front as a summon reads it and the pointer's monitor, then dispatches the event with that press (`Press`) held for exactly that dispatch (rule C1). |
| The page | `settings/command_hotkeys.rs`, `settings/hotkeys.rs`, `settings/mod.rs` | Under the two slots: the list (`{快捷键}　{目标}` and its marks), 新增…, 更改目标, 删除, one recording field (PR 5's field and recorder) with its line, 查找指令 with its matches (01's own search, entries and named actions, never a content action), and a status line. |
| 绑定快捷键 | `settings/commands.rs` (PR 7's page), `ft-prefs-core/src/commands.rs` (`Op::Bind`) | A button beside 停用, enabled for every row but a content action. It opens 快捷键 with the row chosen in the picker and starts its 新增. |

### 10.1 Choices and their reasons

- **Rows of the one table, not a second registrar.** SAFE-402's order (register, save, release) and REQ-416's refusals
  then hold for command rows with no copy, and PR 6's guard yields and returns them as any row.
- **What a command acts on is its own press (C1).** `command_press` reads the window in front before anything changes,
  with the same `foreground()` a summon uses. It sets `Press { front, origin }` by `press_at`. `origin` is the one a
  summon from hidden would take from that window: another program's window, or the open settings window, which D9
  counts as another window. `None` stands for "no outside window", a value of its own: a window of FinalTools (the
  input window, the history, the picker's overlay, a dialog) or no window. So 窗口信息 by a command hotkey from 设置
  shows the settings window's facts, as Enter after a summon from 设置 does. A unit test runs both paths over the same
  windows. `Press` is set only around the dispatch of the press's own event and taken by the tool it runs, so no
  remembered origin is ever used: not a summon's, not the history surface's, not an earlier command's. Only an
  ordinary Enter uses the surface's origin (`tool_target`). Where the focus returns after a failure (D9,
  `hidden_origin`) is kept apart from this.
- **A press while we wait for an answer starts nothing (C3).** In the input window nobody can press Enter on a second
  command while a confirm step shows, so by REQ-418 a press cannot either. A command hotkey pressed while any confirm
  step shows (a command's or an ordinary one) or while the picker's overlay is up is dropped in `command_press`,
  before its press is made, with one log line. The step stays as it is with 取消 selected, and the live pick stays.
  A held or repeated chord therefore never restarts or answers a step. The session agrees: a `CommandHotkey` that
  reached it during a step would be the step's, which does nothing with it. The summon and history hotkeys during a
  step keep D8's behaviour.
- **The named tools from a hidden launcher (C2).** 窗口信息 and 取色 check that the window in front at the press is
  still in front, where an ordinary Enter checks the launcher; their files are unchanged (the window to check was
  already a parameter). 设置 opens, or brings its window forward, through the tray's entry, which has no foreground
  precondition, whenever the press was not made in the launcher.
- **The picker is always on the page.** 新增… adds for the match selected in it and then records the hotkey; 更改目标
  sets the selected row's target to it. No dialog and no second recorder. 绑定快捷键 on 指令 puts its row first among the
  matches when the search does not list it (a disabled entry).
- **D8 without an exception.** A command hotkey's confirm step is confirm-only and on the pointer's monitor, whether the
  window was hidden or showed a query. The box shows empty and no attachment chip shows while the step shows, and
  the session keeps its text, its attachment and `hidden_at`. Over a shown window the order is: the box is emptied
  and the attachment leaves the scene, then the window moves. From hidden, every way the step ends hides the window
  and puts both back. From a shown window, a cancel (取消, Esc, a click elsewhere, typing) shows the query, the
  attachment and the placement it had, with the hide time untouched. If the monitors changed during the step, the
  saved placement is checked again by the rule for a visible window after such a change (`placed_again`). It is kept
  exactly when the monitors did not change. The results are built again for the attachment brought back, since a
  refresh during the step (a scan, the user items checked) built them without it; the selection is kept when its row
  is still there. Then a summon or a deactivation acts on that window as usual, and typing
  is dropped. A confirmed step hides the window as from hidden, the hide time as it was before the step. An ordinary
  Enter's step is unchanged.
- **A held chord (K-410).** `MOD_NOREPEAT` gives one `WM_HOTKEY`; once the confirm-only window is in front, the held key
  repeats into it. A held Enter never confirms (03). A repeated `WM_SYSKEYDOWN` of F4 (previous-state bit set) is
  swallowed while any confirm step shows, an ordinary Enter's too (`repeated_close`), so PR 3's SC_CLOSE-as-Esc does
  not close the step at the first repeat; a fresh Alt+F4 still does.
  Whether the held key's repeats reach the input window as such messages is not established by the pages: the two arms
  are proved by unit tests, and K-410's desktop test reports the count it saw as an open claim.
- **The rows as they stand.** The command rows are published to the page with every change of the fixed rows (a
  change, a recovery, a retry, a non-empty reconcile, a hand edit), so the recorder's view of what is held is current.
- **Marks and lines that fit.** A row's marks are its target's (目标已失效 or 已停用) and its hotkey's (不可用), both when
  both apply; they are drawn whole after the main part, which is cut with an ellipsis first. The reason and the status
  line are as high as the text each says now (PR 5's estimate), so the page is laid out again when one changes. An
  empty list draws its one row as 还没有指令快捷键。; a list with no item draws only its focus frame.
- **A row's target is kept by key.** A target that goes (uninstalled, removed, disabled) leaves the row registered and
  marked; when it comes back the same row works with no new binding (REQ-419).

### 10.2 Limits

- A row unavailable at start has no notice of its own (REQ-416 ③ asks only for the summon's and history's); its line on
  the page says it.
- A target missing at start because the catalog is still scanning counts as missing until the scan ends.
- A gone target is named from its key: a user item's file name as the key holds it (upper case, `FT-X.EXE`).
- A disabled entry can be bound (REQ-425 with REQ-419): its row is marked 已停用 and a press gives the failure notice
  until it is enabled.
- A summon over a confirm-only step that opened from hidden brings no copy in. The app asks the session whether a copy
  may be brought in before the summon is handled (`may_bring_in`, 01 and 03's code), and the step still shows then.
  The summon shows the retained query by its rule; the next summon from hidden brings a copy in as usual. Changing
  this would change sealed code outside D8's lines (`d8_a_summon_over_a_hidden_origin_step_brings_no_copy_in`).
- Over a shown window, the confirm-only step's move to the pointer's monitor can show one stale frame of the result
  rows before the step is painted. The box is emptied and the chip removed before the move, and the code that moves
  and paints the window is unchanged. This is cosmetic.

## 11. The 剪贴板历史, 动作, 数据 and 关于 pages; diagnostics and the log (PR 9)

PR 9 builds the plan's PR-10 and PR-11. No crate, `windows` feature, hook, thread or timer is added. The four pages
were appended at the end while the PRs were in flight (the owner's ruling of 2026-12-17); section 13 gives their final
places.

| Part | Where | What |
| --- | --- | --- |
| The pages | `settings/form.rs`, `settings/more.rs` | One column of labels, switches, lists, fields, buttons and a read-only text box, made and placed by `Form`. A page holds no value of its own: it shows what the app's `MoreHooks` give and sends each edit back against the values it showed. Typed text is committed on Enter, when the focus leaves (a posted commit), at a page switch and at a close; Esc puts the value in effect back. A refusal, a stale answer or a cancelled confirm at a switch or close keeps the window open with the reason showing. |
| 02's fields | `ft-prefs-core/src/clipfields.rs` | 最大条数, 保留天数 and the four size limits, with 02's own ranges. A size takes an integer with an optional unit `B`, `KB`, `MB` or `GB` (1024-based; no unit is MB, full-width digits accepted) and shows exactly (`1 MB`, `512 KB`, `1000 B`). |
| The dry run and the one step | `ft-clip-core/src/history.rs`, `ft-clip-win/src/engine.rs` | `History::would_remove` counts `removals` itself, so the count and what `set_settings` removes cannot differ; a property test over 300 generated histories checks it. `History::set_settings_if(settings, agreed, now, store)` applies only when that count, at the same `now`, is zero or `agreed`, and otherwise returns the count and changes nothing. `Engine::set_settings_if` runs it in one call on the engine thread, so no copy and no clock tick comes between count and removal. Both are additions; nothing existing changed. |
| The hold | `ft-prefs-core/src/cliphold.rs`, `app/pr9.rs` | The two records and the decisions of section 11.3 over a `Host` trait, so tests can force any order of events; the app is the real host. |
| 03's fields | `ft-prefs-core/src/actionfields.rs` | 带入时限, one switch per built-in action but 设置, the engine list and the terminal. Since 2027-01-02 also 置顶窗口的边框, the last row of 动作 (`docs/03-actions/design.md`). Every rule is 03's: `Engine::new` and `TerminalSetting::new` decide, and the page shows their reasons. |
| The hub | `app/pr9.rs` | Each edit reads the store's generation, then drains the mailboxes, compares with the values the page showed, and saves under that generation. A clipboard edit that is stale is declined. 详细日志 and 03's edits are rebuilt once on the newer values, as `general_apply` does. |
| Diagnostics | `ft-prefs-core/src/diagnostics.rs` | Built from numbers only: version, Windows version (the one `ver` shows, section 19), each monitor's size and DPI, and counts. The type holds no string from user data. |
| Notices | `ft-launcher-win/build.rs` | Generated into `OUT_DIR` from `Cargo.lock` and Cargo's unpacked registry sources (D13), so no licence text of another project is committed and `--offline` builds work. |

### 11.1 Choices and their reasons

- **Confirm before history goes (REQ-429, SAFE-404).** Every edit of 剪贴板历史 that changes a limit first asks the
  engine how many items it would remove. More than none opens a confirm that defaults to 取消 and names the count.
  After the confirm, the stored settings are read again, and a changed file declines the edit (H4). The new limits are
  then stored, and only after that applied through the engine's one step with the confirmed count (T4 in section
  11.3). A count that moved is asked again; 取消 then, or a refusal, stores the earlier limits again. When the count
  cannot be had (no engine, still starting), only a change that lowers nothing is made. Any other is refused, with
  剪贴板历史还在启动，请稍后再试。 or 剪贴板历史没有在运行，无法得知会移除多少条，这项更改没有进行。 (H3).
- **Every other path holds (H2).** See section 11.3. 记录剪贴板历史 stays on after a reset, as REQ-408 and K-429 say.
- **The default button of every confirm is 取消 (D1).** The prompt answers `DM_GETDEFID` with 取消: "If a default
  push button exists, the high-order word of the return value contains the value DC_HASDEFID and the low-order word
  contains the control identifier" (Microsoft Learn, DM_GETDEFID). 取消 also carries `BS_DEFPUSHBUTTON`.
- **`trace()` at runtime (REQ-437).** It writes when 详细日志 is on. Test builds write it always, as before, unless the
  data folder holds `test-verbose-rule.txt`. Every trace line was read: windows are named by process id and class,
  and no line holds clipboard content or typed text.
- **Clearing the log.** `launcher.log` is cut to nothing through a handle of its own and `launcher.log.1` is removed.
  The log thread opened the file to append, and for such a handle "write operations will not overwrite existing data"
  (Microsoft Learn, File Access Rights Constants, FILE_APPEND_DATA), so its next line lands at the start of the
  emptied file.
- **The engine draft (G1-4, the third fix round's R3, the fourth's S3).** The 名称 and 地址模板 fields are a draft of
  the row they were filled from (`actionfields::draft`). What was typed on a row is saved onto that row or onto none.
  The product gets it by construction: every engine edit that names a row (保存修改, 删除, 上移, 下移, 启用/停用)
  carries the row it was built from (`actionfields::row_edit`), and `actionfields::apply` refuses it as stale when
  the row at that index is not that row, so no ordering of a pending commit, an outside change drained in between or
  a late refresh can put text onto another row. The page makes every pending commit (a typed 自定义终端命令) before
  it builds the edit, so the stale refusal is the exception. Only an applied 新增 or 保存修改 loads its row; on a stale
  or refused edit the draft goes back as it was and the ordinary rule below remaps or clears it, and a save refused for
  its content keeps the typed text on its row. The page's own applied edit carries the row once, by its own indices,
  from the list it was applied to: a move follows the row, a removal
  of it or 恢复默认 drops the draft, and the list the edit itself shows again does not move it a second time (the draft
  is out of the page while the edit is applied). A list changed elsewhere keeps the row only where its name and template
  were the only such pair before and are the only such pair in the new list, with the same switch (rows that differ
  only in their switch, turned the other way round elsewhere, would otherwise look like the same row); otherwise the
  draft and its fields are cleared and the page says 搜索引擎列表已在别处更改，无法确定刚才选中的是哪一项，请重新选择。
  Known limit: a change elsewhere that removes the draft's row and adds one with the same name, template and switch
  cannot be told from no change to that row, so a later 保存修改 goes onto the new row, which holds exactly what the
  draft's row held.
- **Seams.** 打开数据目录, 打开日志文件夹 and 复制诊断信息 open the folder through the shell and copy through 02's
  engine (03's copy path) in a normal build. A desktop-tests build only appends what it was handed to
  `desk-handed.txt`. Clipboard history for the desktop tests is seeded into the store before the engine starts
  (`test-clip-seed.txt`), so no test writes the clipboard.

### 11.2 Limits

- In normal operation the log is bounded by 01's rotation: two files of about 1 MB each, and the 数据 page shows how
  many there are and their size together. Two cases are known and not fixed here, because the fix is in sealed
  `ft-win-common/src/util.rs`:
  - A batch the log thread already queued can be written after a clear (review G2-1).
  - A failed rotation lets `launcher.log` grow past its bound (review G2-2).

  After a clear, the log thread's own size count is stale, so the next rotation can come early; that costs only older
  lines. The log is not anonymous. With 详细日志 off it holds no clipboard content or typed text, but on faults 01's
  and 02's existing lines name files and folders, which can contain the user name.
- 使用历史's size on the 数据 page is an estimate: the length of its compact JSON, not its share of the file as
  written.
- The Windows version in diagnostics is `major.minor.build.revision`. The display version (such as 24H2) is not shown,
  because no Microsoft page documents where to read it.
- A confirm that is cancelled while the window is closing, or while a page is switching, keeps the window open on the
  page with the value in effect.

### 11.3 The clipboard hold: two records

What must hold is SAFE-404 for the three limits whose lowering removes recorded items (最大条数, 保留天数,
图片总量上限): "在任何路径下都不会未经确认就执行". The second fix round (pr9-fix2.md) rules it with two records that are
never mixed:

- **Asked**: the limits in `clipboard.json`, 02's file: what the person or an outside edit asks for.
- **Applied**: the limits the engine runs with. 04 keeps them in `clipboard-hold.json` in the data folder, outside
  02's file and outside any backup (REQ-433, the owner's approval), and writes the file whenever they change:
  `{"v":2,"applied":{...},"told":...}`. `told` is the asked limits the person was told are held, so a restart does
  not tell them again.

A hold is not a third thing. It is "asked is lower than applied in some bound" (`cliphold::held`), and the page shows
it with 按当前设置整理历史….

**Properties.** They keep H1 to H4 and close the holes the re-check found (A, C, D).

- **T1. Applied goes down only through `set_settings_if`**, with count 0 or the count the person just confirmed. The
  engine starts on the higher of asked and the recorded applied limits, each limit on its own (`cliphold::start`, the
  third fix round's R1). A start never lowers anything, and a raise never removes anything, so taking the higher is
  always safe: a stale lower record that comes back starts on asked, a raise stored but not yet in force comes into
  force at the next start at the latest, and a hold survives a restart (asked lower than applied starts on applied).
  When the start is above the record on disk, the record is written first; if that write fails, the file is removed
  (S1), the engine starts anyway, and each reconcile tries the write again. A raise is recorded before the engine runs on it and a lowering
  after. If a raise cannot be recorded, the engine is not raised, and the next reconcile tries again.
- **T2. Unknown applied.** A missing, unreadable, damaged, other-format or out-of-range file is unknown. With a
  history store there (the `clipboard` folder), unknown is the range maxima, and the attachment's reconcile works from
  there. A folder verified absent (`try_exists` answering `Ok(false)`) is a first run whatever else is on disk (S2):
  the engine starts on asked, the record is written with it and `told` is cleared, even if a record survives from a
  run that stopped before the store was made, so copies taken before the windows attach cannot make a false hold. An
  error from `try_exists` takes the history path. A store that exists and holds no items is treated as a history:
  telling it apart before the engine starts would mean opening the store a second time.
- **T3. Reconcile** (`cliphold::reconcile`). Asked equal to what the engine runs on: only the record is checked, and
  written if it differs from the file (the file is read again each time, so one deleted or changed by hand is
  written again). Asked removing nothing: applied through the zero-count step and recorded. Otherwise held: the
  engine keeps its limits, raised where asked raises them, with every other value asked's, and the person is told by
  a notice unless already told of these limits. It runs at every engine attachment (also when the stored settings
  give what it started on), whenever settings arrive, whenever the 剪贴板历史 or 数据 page is shown or refreshed,
  after 整理, and after a clear.
- **T4. No item is removed unless the count was zero or the person confirmed that count, and no lowering reaches the
  engine when the save was refused or stale at the call** (restated in the third fix round, R4). A change of the
  limits (`cliphold::change`) is asked first, then stored, then applied with the confirmed count. A refused or stale
  save stops before anything is lowered. A count that moved after the save is a valid hold, and the person is asked again. 取消 then, a refusal or
  too many moves store the earlier limits again. If that save fails as well, the new limits stay stored and held
  (设置 says they wait for 整理). A raise whose record cannot be written, followed by a failed put-back, leaves the
  raise stored and not yet in force; it removes nothing, and the next reconcile applies it.
- **T5. A verified unchanged start expires as 02 always did.** Asked equal to the recorded applied limits: the engine
  starts on them and ordinary expiry by age and count runs, with no question and no notice.

**The record's fault model (the fourth fix round's S1, final).** Guaranteed: a start never runs the engine below
what it last ran on, and nothing is removed without a zero count or a confirmed count, across any order of stops,
outside edits of `clipboard.json`, failed reads and failed writes of the record. A write of the record that fails
removes the file: an absent record reads as unknown, which starts on the maxima over a history and asks before
anything goes, so a failed write never leaves an older, lower record to be believed. This holds for every write: the
prewrite at a start, the write before a raise, the write after a lowering, and the retries. **Excluded, the one named
limit:** a record file that can be neither written nor removed for the rest of a run in which the engine ran above it,
and that is readable again at a later start. Also outside the model: `clipboard-hold.json` edited by hand.

H3 (unknown or refused means unchanged) and H4 (the generation is read before the mailboxes are drained and the save
is made under it) stand as before. Arrivals during a change (the change's own save, an outside edit under the
question) are reconciled once, at the change's end.

**Known limits.**

- The excluded class of the fault model above: then the start can be lower than the engine ran on, and items above
  the old record's limits go without a question.
- With a history present and the record unknown (the first start of this build over an older history, or a lost
  record), the engine starts on the maxima and the first reconcile asks before it removes anything, including items
  that the old build would have expired silently at that start. It asks once; nothing is removed unasked.
- A save the store accepted and its writer later fails to put on disk is the settings writer's general limit (PR 10
  is rewriting that writer), and applies to every setting. For this one: the removal the person confirmed has
  happened; after a restart the setting shows the old, higher value again, and by T1 the engine starts on it. PR 9
  builds no wait for the write.
- Between two reconciles, a change of the history alone does not end a hold. With 10 lowered to 3
from outside and four items, deleting one in the history window and copying again leaves four under 10 until the next
reconcile. The hold only ever keeps more items, never fewer. Ending it at once would need a line in the sealed
history notification in `app.rs`, which is not approved. `cliphold::tests::known_limit_a_history_change_alone_does_not_end_a_hold_until_the_next_reconcile`
shows it.

**PR 10.** An import or a restore of the defaults that changes clipboard settings:

1. calls `pr9::removal_count(new)` for the count its own confirm names;
2. after that confirm, calls `pr9::apply_agreed(new, count)`, which stores `clipboard.json`, applies through the one
   step and records the applied limits. `Agreed::Recount(n)`: the count moved and nothing changed, so ask again with
   `n`. `Agreed::NotDone(text)` says why nothing changed;
3. never writes `clipboard.json` or `clipboard-hold.json` itself, and never imports, restores or backs up
   `clipboard-hold.json`.

A clipboard group written any other way arrives as an outside edit, and is held if it would remove items.

**Tests.** `cliphold::tests` holds the model: an engine of items with identities and ages; the store with refusals,
staleness, and saves accepted then written, failed or superseded by an outside edit (lost at a stop); the record on
disk with failed writes (each removing the file, or, with a removal fault, leaving it), deletion, damage, and a read
fault that hides valid bytes for one start and shows them again later; engine refusals; stops split from starts, so
`clipboard.json` and the record change offline in between; starts with copies taken before the windows attach,
attached or not; starts whose engine does not start; a first run with no history store; and the person's answers.

- 3,000 random schedules of 60 steps, with faults at every step, assert:
  - a start is never lower than the engine last ran on, outside the excluded class, which the test defines as above
    from the fake's own fault history (the last write of the record failed and so did its removal, nothing succeeded
    since, and the record it holds is readable at the start and lower than the limits the engine last ran on) and
    counts;
  - no start outside that class removes an item the engine's last limits kept;
  - every lowering reaches the engine only for the accepted limits, and every removal was confirmed or counted zero
    (T4 as restated);
  - after a fault-free reconcile, T3;
  - after a change that did not apply, checked directly against the asked limits, the engine's limits and the items
    from before the step: nothing removed by a lowering, every item the earlier limits kept still there, and either
    asked as before or a hold, each engine limit between its earlier value and asked's; or, on its exact fault
    sequence (the save done, a record write that failed or an engine refusal that happened, the put-back refused),
    the attempted value stored, strictly above the engine's limits, which are exactly as before.
- Named tests cover:
  - the start rule: the higher of asked and applied, unknown with and without a history;
  - R1: the reviewer's two-restart schedule (record 3 unreadable and unwritable, asked 10, a fourth copy, the record
    readable again: all four items survive);
  - S1: record 3, asked 10 offline, the prewrite fails, a fourth copy, a stop before the first retry, asked back to 3
    offline: the start finds no record, takes the maxima and holds the fourth item (all four ids survive); and the
    excluded class shown to be reachable when the removal fails too;
  - R2 and S2: a first run with two copies before the first reconcile and 最大条数 1: no hold, also over a record that
    survived from a run that stopped before the store was made, and after a start whose engine did not start;
  - a completed save that supersedes an older pending one, through a restart;
  - R4: a confirmed save accepted and lost on disk: the removal stands, the restart shows and runs the old value,
    nothing more goes; a pending save superseded by an outside edit is not written;
  - a raise stored and not in force on its exact fault sequence: nothing removed, in force at the next start;
  - the offline edit of `clipboard.json`;
  - the record deleted after a cancel;
  - a failed record write, then a restart;
  - an outside lowering with no engine, then a restart;
  - the stale and the refused save with five 400-day items;
  - the offline raise back;
  - T5;
  - the hold ending on a confirmed trim, on limits that go back, and on a count that fell to zero;
  - the known limit.

`actionfields::draft::tests` checks R3 and S3: 5,000 random sequences over lists of three names with switches, so
equal rows are common, with local moves, removals, toggles, 新增, 保存修改 and 恢复默认 and changes elsewhere that the
page sees at once or only later, so edits are built from an older snapshot than the one they are applied to and are
refused as stale when their row moved; each row has an identity the page never sees, and a kept draft is always on
its own row. Named: row 0 of [必应, Google, 百度, 必应] typed on and removed; A typed on in [A, B], moved down and
saved. `actionfields::tests` holds the reviewer's two S3 sequences where the page builds the edit: 保存修改 built on
[A, B] for A is stale against [B, A] and lands on A after the remap; against [B] alone it is stale and the draft is
cleared.

`ft-clip-core/tests/dry_run.rs` covers the one-day boundary and a copy during the question on the real `History`.
The desktop tests cover the same paths through the window, with restarts: the offline edit, the record deleted after
a cancel, the offline raise back, and an outside edit with no engine; and on the 动作 page, two engines of one name
(the twin switched off and checked so in the file, then equal again before the removal), a draft moved down then
saved, and every engine removed with the empty list then given the focus (the empty-text paint of PR 7's guard,
52f2a27): the launcher still answers.

## 12. Backup, import and restore defaults (PR 10)

PR 10 adds 导出备份…, 导入备份… and 恢复默认设置… on the 数据 page (REQ-433 to REQ-435, SAFE-405). No crate,
`windows` feature, hook, thread or timer is added.

| Part | Where | What |
| --- | --- | --- |
| The backup | `ft-prefs-core/src/backup.rs` | Pure. One JSON file: `format` `finaltools-backup`, `v` 1, the four group files' objects as the store writes them, the startup entry as a flag, and the command data (user items, aliases, pinned). No clipboard history, usage history, recents or window position (D3). `decode` reads a file of at most 4 MiB, runs each group's own decoder and then `check`, which refuses the whole file on the first rule it breaks and names the item: a hotkey of a bad form, two equal global hotkeys, a custom command missing when it is chosen, a blank or repeated user item, an alias PR 7's rule refuses, a repeated or content-action pin. Import never loosens a rule: every value goes through the rule a hand edit goes through. Export runs the same `check` first and warns when the file would be refused. |
| The journal | `ft-prefs-core/src/journal.rs`, `ft-launcher-win/src/backup_disk.rs` | All or nothing across files (SAFE-405), by the five properties below. A run: nothing of a journal's in the way; `import.staging` names the temporary files the run will create (created exclusively, forced to disk); each new file as `<name>.import-tmp`, created exclusively and forced; `import.pending` written as `.tmp` and renamed (the commit point); then each file moved to its keep name if the manifest says so, each temporary file renamed over its file (`MoveFileExW` with `MOVEFILE_WRITE_THROUGH`), the startup entry set, the manifest removed once it is. |
| The store | `ft-launcher-win/src/storage.rs` (`Store::replace`) | Under the files lock: the generations the caller took its values at (a group accepted since refuses), each value through the save boundary, a group file that could not be used or read given a keep name for the journal to move after the commit, the journal run, then each group accepted as if read anew, with queued saves dropped and the value delivered through its link, as a hand edit's is. The journal is looked at once, before the first load, save or replacement. |
| The session | `ft-launcher-core/src/session.rs` (`Command::ReplaceCommandData`, owner approved) | Replaces the user items, aliases and pinned list whole; recents and usage history stay, a dropped item's too, so an item imported back finds its history again. |
| The hub | `app.rs` (`export_backup`, `import_backup`, `restore_defaults`, `backup_ui`) | Confirm, then replace. The session takes its command data inside the commit, before the mailboxes are drained, so its next save cannot write the old data back. |

### 12.1 What the journal must hold

**The fault model these properties are claimed for.** In scope: the process stops at any step; one I/O failure at
any step, once or from then on; a second start of the app; whatever the person does in the app afterwards. Out of
scope, as known limits:

- another program creating or changing files in the data folder under the names FinalTools reserves for the journal,
  between a stop and the next start. The reserved names are `settings.json.import-tmp`, `clipboard.json.import-tmp`,
  `actions.json.import-tmp`, `preferences.json.import-tmp`, `userdata.json.import-tmp`, `import.pending`,
  `import.pending.tmp` and `import.staging`. In a person's words: do not put files with these names in the data
  folder;
- a second, independent failure while a failure is being handled.

Out of scope never means anything goes: in every case nothing outside the exact names of J4 is deleted, moved or
overwritten.

- **J1, all old or all new.** After a stop at any point of an import or a restore, and after the next start, the group
  files (and `userdata.json` for an import) are all the old ones or all the new ones. Before the commit no original
  file is moved, renamed or changed: a file kept aside is moved by a step the manifest records, after the commit. A
  failure before the commit leaves the folder as it was, and the notice says nothing changed.
- **J2, committed means finished first.** A committed manifest is rolled forward at the store's first load, before
  any group is loaded, before the session and the hotkeys are built, and before any save. If a rename keeps failing,
  the journal stays and no group file is written in this run: in the run that made the import, the notice says the
  files were only partly replaced and that nothing is saved until the next start; at a start that cannot finish it,
  every group runs its defaults and the start notice says the import is not finished and will be at the next start.
- **J3, one owner.** `Store::open` changes nothing in the folder; recovery and clean-up run at the first load, or
  before the first batch of saves, which only the process that owns the folder makes. A second start hands over
  without touching the journal or the data files (the log is outside this claim: an existing log line of the start
  is written before the ownership decision). The writer looks at the journal before any batch with a save in it and
  drops the batch while a committed journal is unfinished; a batch with nothing in it looks at nothing, so a second
  start's store, opened and dropped, does not recover.
- **J4, only its own files.** Recovery and clean-up act only on the four group files, `userdata.json`, their
  temporary and keep names, the manifest and the staging record. A manifest or staging record naming anything else,
  an absolute or parent path, a name twice, or of a form this build does not know, is refused, logged and left in
  place; nothing is deleted on its account, and no import runs while it is there. The manifest, the staging record,
  each file entry and the startup entry must be JSON objects of exactly the written form: each file entry with its
  `keep` (a name or `null`, never left out), the startup entry with only `on`, and a staging record complete as the
  writer makes it (the temporary files of a nonempty set of the five files, in their order, then the manifest's). A
  positional array, a member left out or added, or any other form is refused the same way; a refused manifest also
  freezes the store as J2 says, since it may stand for a committed run. Because it stays byte for byte, its start
  notice names `import.pending` and promises nothing about a later start (unlike the pending notice of a run that
  could not be finished yet), still with the defaults and no saving; an import or restore meanwhile is refused by
  the same name. A temporary file is removed only when a staging record names it; one that exists
  already makes the run refuse before it creates anything. A staging record that is a strict beginning of one this
  build writes (a stop while it was being created) is removed alone; any other text that is not a whole record is
  refused and left.
- **J5, the startup entry** (owner item 26). It cannot be atomic with the files, and it never outlives them.
  - **J5a.** The startup entry is applied only by the run that finished its own files, once, by the 常规 page's
    rule: the raw entry, the executable it names and its approval are told apart; switching on an entry the system
    switched off is refused, as on the page; applied means the requested state was read back.
  - **J5b.** If it was not applied (refused, failed, or not confirmed), the operation's own notice says so by name
    and where to set it. Nothing tries it again.
  - **J5c.** In every other case it is not applied and the person is told: a start that finishes the files of a
    journal with a startup entry, or finds them all in place, applies nothing; its start notice says the startup
    setting from the backup may not have been applied and where to check it. So an old startup choice is never
    applied over a later choice of the person.
  - The manifest is removed only after the notice that tells what became of the entry is placed, so a stop between
    deciding and telling is told at the next start. A file a start's recovery kept under another name is named in
    the same start notice, taken once, so no later notice (the first drain of the mailboxes) places over the
    warning; so is one an earlier, interrupted start of the same journal kept, found by its keep name (a run starts
    only when no keep name exists), once per file. A new import or restore starts only when no journal is there:
    one whose files are in place is told about first (that attempt changes nothing), and while one is unfinished
    the new operation is refused with the pending notice.
  - An export when the entry cannot be read, or in a build with no startup entry, is refused with its reason.
- **The clipboard history's limits** (the integration with PR 9; J5's rule a second time). The journal's set keeps
  `clipboard.json`, with the backup's or the defaults' values and its three limits (最大条数, 保留天数, 图片总量上限)
  left as stored, so the history hotkey and every other value are all or nothing with the rest. The clipboard file is
  guarded like the other replaced files: the generation is read before the links are drained and the stored limits
  copied, and a value accepted from outside since refuses the replacement (fix round 4, M1; an import with
  `IMPORT_STALE`, a restore takes its values again once). The wanted limits
  are kept for every run, and the run that finished its files decides at its limits step, on the clipboard settings
  in effect then: equal, nothing to do; different, the count first (`removal_count`). Zero applies; a positive count
  the person did not agree to in the confirm step is asked first; a count that moves under PR 9's step is asked again
  only while another attempt remains (four in all, as PR 9's own). Whenever the count cannot be had (no engine, the
  lookup failed), a raise too, the limits stay as stored, `apply_agreed` is not called, and the question and the
  result say so; when the question said so, the limits stay for that run even if a count can be had by the step (M2).
  Whatever the run hands to PR 9's step is built on the clipboard settings read after the last question, so a field
  changed from outside while a question was open (recording switched off) is carried, not written over; an answer
  given on limits that were changed from outside since is not used: the new count is asked while a round remains,
  else the limits stay (M1). Declined, or the step not done, the limits stay and the result names them; PR 9's Waiting (the new
  limits stored and held after a failed put-back) is said in PR 9's own words alone. A start never applies them; its
  notice says, in one fixed sentence beside the startup warning, that the limits from the backup or the defaults were
  not applied if they differ, and where to check them. The journal never reads or writes `clipboard-hold.json`, and
  no backup holds it. So: all five files or none; the three limits and the startup entry after them, once, by the step
  the person confirmed; nothing removed from the history except through that step with a zero or confirmed count.
- **The record closes only once the limits are on disk** (fix round 3, L1). PR 9's step queues its save of
  `clipboard.json` and tells the engine; the store's writer puts the bytes on disk on its own thread. The run places
  its result, then waits for the store's own flush (at most 2 s, the bound an action that ends the session waits) and
  removes its manifest only when the flush answers that everything saved so far is on disk. Not confirmed, the
  manifest stays: a stop before the bytes arrive is told by the next start (`Report::LimitsNotApplied`), and the next
  backup flow of the same run asks the flush again first and removes the manifest once it answers; until then an
  import or a restore is refused with the notice of an earlier run that is not finished. No timer and no polling.
  A manifest whose removal fails (the flush confirmed, the file busy), at the end of a flow or at start, is treated
  the same: it is not logged as closed, and the next flow tries the removal again (fix round 4, G2 A).
- **One backup flow at a time** (L4). From the first file dialog to the last result no second export, import or
  restore starts: the 数据 page's buttons and the test command do nothing while one is open (no dialog, no text).
  Only the flow whose journal finished closes a manifest, after its result is placed; a refusal, an export or a
  cancellation closes none. The one exception is a close this run already made and that did not complete (L1's
  unconfirmed flush, G2 A's failed removal, at the end of a flow or at start): each next flow tries it again first.
- **What a start has to tell stays on screen** (L5). The start's report (the startup-entry warning, kept files, the
  clipboard limits sentence) is not replaced by PR 9's hold reminder: while it is still the notice on screen, the
  reminder is placed after it on the same notice; otherwise the reminder shows alone, as before. This is the one
  line of PR 9's that PR 10 changes (`app/pr9.rs`, the host's `tell` calls `show_reminder` instead of
  `show_notice`).

### 12.2 Choices and their reasons

- **REQ-435 and the clipboard history.** Backup, import and restore defaults never clear or overwrite the clipboard
  history itself. When a restore or an import makes a history limit smaller, the entries beyond it go only through
  PR 9's confirmed step, with the count the confirm step named, as when the limit is lowered on the page (owner's
  item 26; the clipboard limits rule in 12.1).
- **D11 on restore defaults.** The restored summon and history hotkeys are adopted before the command list, and
  each takes its value from a command row that holds it (PR 8's table, `take_from_commands`). That command hotkey
  is not deleted: it stays in the list, unregistered, as `SameAs(Summon)` or `SameAs(History)`, shown unavailable,
  and a restart comes to the same table. The notice is read from the table after the replacement
  (`backup::taken_by_globals`) and names the command, the hotkey and where to change it, so a pair kept by the swap
  rule below names no row. After every import or restore the rows the system refused are tried again once
  (`retry_unavailable`): a value the replacement left as it was is not adopted again, so a default another program
  held earlier is registered here once it is free.
- **The order of the two global hotkeys.** When both change, the one whose new value the other holds now goes
  second. When the new values are exactly the current ones swapped, neither changes and the notice names both: a
  swap would need a moment with one of them free, and REQ-416 allows none.
- **The startup entry, in a person's words.** If Windows refuses to change 开机启动 during an import or a restore,
  every other setting is already in effect; FinalTools says so and says where to set it. It does not try again
  later, so it can never undo a choice the person made in the meantime. If FinalTools was ended in the middle of an
  import, the next start finishes the files and says that the startup setting may not have been applied.
- **The data folder is made absolute at start** (owner approved), so the Open dialog, which may change the current
  directory ("This flag is ineffective for GetOpenFileName", OPENFILENAMEW on `OFN_NOCHANGEDIR`), cannot move where
  the files are read and written.
- **Export** writes through a temporary file of its own beside the chosen one, created exclusively, and refuses a
  destination in the data folder and a file larger than import takes.
- **Known limits of the clipboard step.** Items removed with the person's consent, then FinalTools stopped before the
  new limit reached `clipboard.json`: after the restart the limit is back at its old value, and the start notice says
  that the limits may not have been applied and where to check them; the removed items do not come back. PR 9's page
  has the same window when a save the store accepted is lost, and tells nothing (PR 9's accepted limit). Between PR
  10's count and PR 9's own count inside its step the engine can go away; PR 9's step then stores a raise without a
  count, which removes nothing (PR 9's accepted behaviour). The 2-second bound is the flush wait's only: taking the
  files lock and removing the manifest are not timed (fix round 4, G3).

## 13. The page order

`centre/page.rs` has the pages in their groups, and the groups on the two sides of the centre (section 16). The window
lists a page only when the app installed its hooks (`pages_shown`), keeping this order; the test command for a page
(`WM_TEST_SETTINGS` 6) takes its row in that list, 管理中心 first. An entry that names no page (the tray's 设置, the
设置 action) opens the first page of 设置 listed.

## 14. The input window grown larger (2026-12-23)

The owner's request: settings not in a separate, old-looking window but as part of the input window, larger where it
needs to be. The centre keeps being a window of its own, as REQ-402 asks (a taskbar button, Alt+Tab, movable,
minimised and closed on its own, the input and history windows summoned as ever while it is open). What changed is what
it looks like and where it comes from:

- **One row at the top of both.** The logo, a chip and the box are drawn by the same code (`ft-ui`, `bar.rs`). In the
  centre the chip says which side is open (section 16) with a × and the box searches it. There is no title bar; the row moves the window,
  its borders size it, and a double click on the row maximises it.
- **It opens around the middle of the launcher's place**, across and down, kept inside the work area (`placed`): in the middle
  of the screen unless the person moved the launcher, also when a strip has moved the input window down, and where a
  large panel is (the owner's wish, 2026-12-28; before, it had the input window's top edge). It keeps the size the person gave it until the program ends.
- **Back and closed are two things.** The × of the chip, and Esc that no field, recording or drag took, lead one step
  back; from the page the person came in by, the centre goes and the input window comes up, if that is where they came
  from. The × at the right end, Alt+F4 and the system menu close it and nothing comes
  up. Either way a refused value keeps the window open, as REQ-404 and REQ-405 ask. The input window comes up after the
  centre is hidden, so that what it hands the foreground back to later is the program the person came from.
- **The search** (`PageId::found`) goes by the pages' titles and the names of what is set on them, with 01's matcher, so
  the pinyin and its initials find them too. The column keeps the pages found and says which setting it was. Enter opens
  the first, the arrows walk the column.
- **One scale** (2026-12-24, the owner: the type was too large to look careful). The top row is 48 units high in every window, its box
  18 units; titles 17, names 14, texts 13, notes and labels 12; rows of the column 30. The window opens at 980 × 640 and
  goes down to 680 × 420.
- **Cards.** A page is still a plain list of items. `ft_ui::centre::parts` lays them out: a heading or a gap begins a
  block, a setting and the buttons right after it share a line, the texts after those are its notes, a list is a card of
  its own. No page had to be rewritten for it, and a test checks that no item gets lost.

### 14.1 It grows, and shrinks back

Two windows, one movement (`centre/grow.rs`). REQ-402 needs the centre to be a window of its own, so nothing is
reparented; what the person sees is one surface changing its size:

- Opened from the input window, the centre is shown at the input window's own rectangle, under it, with its first frame
  drawn; only then does the input window go. From there it grows to its place in 220 ms, fast first. The logo and the
  row stay where they are, the chip opens and the page appears as it grows. The page is laid out at its final size the
  whole way, so nothing in it wraps or moves; the window uncovers it.
- A window's edges move at once and its picture a frame later. So each step draws at once (`draw_now`), and while it grows
  the picture is drawn two frames ahead of the window (`AHEAD`): what reaches past the edges is not seen, where a
  picture behind them would leave a clear strip.
- The way back is the same in reverse, in 150 ms, to where the input window will be and as high. There the centre gives
  the foreground to the window below it and stays in sight until the input window lies over it (`gone_back`), so the
  screen never shows neither, and the input window still hands the foreground back to the right program. Asked for again on
  its way out, it turns round.
- The system's own open and close animation is off for the two moments, or the hand-over would fade.
- With "animation effects" off in Windows (`SPI_GETCLIENTAREAANIMATION`), and for a maximised window, there is no
  movement. The tray's 设置 and a notice open the centre at its place at once: there is nothing to grow from.
- A person who takes hold of the window (moves, sizes, maximises it) ends the movement; the rest follows at once.

## 15. 快速设置 (2026-12-23)

The owner's request: what the installer's hotkey step has, for someone who installed long ago. The page is the second under
系统 in 设置 (`centre/guide.rs`): 呼出快捷键, 截图快捷键, Windows 默认截图程序 and 推荐扩展, each a row with how it stands at its end
that leads to where it is set; the first row says how many are open. Nothing on it has to be set. While it shows, the
registrations that failed are tried again and Windows' choice is read every two seconds, so a combination another program
let go of appears without a click. The plug-ins and their words are the installer's (`guide::PLUGINS`; a test compares
them with the script).

## 16. Two sides: 管理中心 and 设置 (2026-12-23)

The owner's request: the window called itself one thing and was the other. Managing goes in 管理中心, settings in 设置,
opened by a gear beside a picture at the bottom left that can sign in.

**The test for each thing on a page**: does it change *what there is to use*? Then it is managed. Or *how the program
behaves*? Then it is a setting.

| Side | Group | Pages |
|---|---|---|
| 管理中心 | 扩展 | 商店, 我的扩展, 服务 |
| 管理中心 | 搜索 | 应用与动作, 搜索引擎 |
| 设置 | 系统 | 常规, 快速设置, 外观, 快捷键, 免打扰 |
| 设置 | 功能 | 输入窗, 动作, 剪贴板历史, 截图与贴图 |
| 设置 | 维护 | 数据, 关于 |

- **Two pages held both and were cut.** 快捷键 keeps the two hotkeys that summon a window, with a button to 应用与动作.
  The search engines have a page of their own; 带入时限 and 终端 stay in 设置 as 动作.
- **One page for one list** (2026-12-29, the owner's wish). 指令快捷键 was the hotkeys of 指令 by hotkey, and the switches of 动作与搜索引擎
  were 启用 of its actions: the same values, each on two pages. Both went into 指令, now 应用与动作, for most of what it lists is no
  command to a reader. 有快捷键 in its column lists every hotkey, each row with all of its own. A hotkey whose command is gone has a
  row there too, under 需要处理 (REQ-419): it can be recorded over, given to another command or deleted. A hotkey's own menu gives it to
  another command. The page 应用 of the plug-ins became 服务, so that 应用 means one thing. 指令 stays the word of the spec and
  the code.
- **扩展 comes first, and is the word** (2026-12-29, the owner's wish). What a person adds to the program is an 扩展 (Extension) in every
  text of the interface. 插件 stays the word of the spec, the code, the files and the docs for authors, and is still found when
  typed. 商店 stands first in the column, and 管理中心 opens on it, so opening 管理中心 fetches the list from GitHub while 允许连接扩展商店
  is on. The switch's note and the README say so.
- **管理中心 is home.** The logo leads there: from the input window, and from anywhere in the centre. In 设置 a row at the top
  of the column does the same.
- **The store is a page beside the column** (2026-12-29, the owner's wish; since 2026-12-24 it had the window to itself). On 商店 the box
  searches the plug-ins (`docs/08-plugins/store.md`, section 6), not the pages. A plug-in's page has no box and lies deeper: the chip says
  the page it was opened from and leads back there, and the column keeps that page marked.
  How a page was left comes back with it: `TRAIL` keeps each page's visit, by which its place and search are found again.
- **我的扩展 lists the installed plug-ins under its row** (2026-12-28, the owner's wish; the page was 已安装, with a column of its own beside
  the pages). The page has the room to the right for the plug-in chosen (`docs/08-plugins/store.md`, section 6). 应用与动作 keeps its column: its
  rows are hundreds, of many kinds.
- **What was open comes back** (2026-12-28, the owner's wish). A press on another program covers 管理中心, which stays open as REQ-402 has
  it. The summon hotkey, or a tap of the Win key, then brings it to the front again, on its page and as it was left, instead of the input window
  over it (`centre::come_back`), if it was in use after the input window was. With it in front, the hotkey is the input window's as before, and from then on
  the input window is what comes. Closed (×, Esc, Alt+F4) or minimised, it was put away; it does not come back by the hotkey. The tray's 显示输入窗 and a
  second start mean the input window, always.
- **The foot of the column** does not scroll: the person, and the gear, lit while the settings are open.
- **Back goes up, never sideways** (`TRAIL`). 管理中心, 设置, the account are three depths. Going deeper remembers the page
  left; moving on one level or up forgets what is below. So at most three steps back lead out.
- **A search goes through both sides**, the one open first; the hits of the other are one group that says where they are.
- **A notice opens the page its hotkey is changed on**: 应用与动作, narrowed to 有快捷键, for a command's, 快捷键 for the other two.
- **The account** is the person's at yohaneowo.com (the owner's decision of 2026-12-23), and everything works without. It adds
  their name and picture, and lets the plug-ins they allow send files with it (REQ-451, 2026-12-29; `account.rs`, `centre/account.rs`). 登录 waits at a port
  of 127.0.0.1 and opens the site's page in the browser; the person signs in there, with Google or Discord, and allows it, and the
  browser brings a code back to that port, which the program trades for a token (RFC 8252, RFC 7636). No password and
  no browser session comes near the program. A code to compare by eye, the first design, was dropped: it is one step
  more on the same computer, and a link someone else sends could have the person allow a stranger's sign-in, which an
  answer that only comes to this computer cannot. The port is closed when the wait ends, after ten minutes at most. The token reads the name
  and picture and signs itself out. It is kept with them in `account.bin`, encrypted for the Windows account, and no
  backup takes it along. Nothing is asked of the site before the first 登录; after it, once an hour at most as the centre opens and
  once a minute at most as the account's page does. A site that does not answer signs nobody out; one that no longer knows the
  token does. 退出登录 is at once here, and says so when the site could not be told. A test build reaches only a loopback
  address (`account-test.txt`) and opens no browser. The plug-ins allowed are kept by id and name in `account.bin` too, so they go with the
  sign-in, and no backup, import or 恢复默认 touches them. The page lists them, each with 收回; a row leads to the plug-in under 我的扩展. What a plug-in gets is a pass of an hour at
  most, which the token is traded for each time (`POST /api/app-login/send`); the question and the messages are in
  `docs/08-plugins/native.md`, section 3. A sign-in made before the site knew of sending gets no pass: the plug-in's
  button then signs it out and opens a new one. The spec has it as REQ-438 (定稿 2, which resolved
  the question it came with).

## 17. The language of the interface (REQ-442, 2026-12-27)

| Part | Where | What |
| --- | --- | --- |
| The texts | `ft_common::lang` | `Text::new(zh, en)` for a text with a name, `tr!` and `trf!` where it is used. Both languages stand side by side in the source; there is no file of translations |
| The setting | `ft_prefs_core::prefs::UiLanguage` | `language` in `preferences.json`: `system` (the default), `zh-CN` or `en` |
| What Windows shows | `ft-launcher-win/src/language.rs` | `GetUserDefaultUILanguage`, which Setup asks too, read once: a Windows that changes its language signs the person out |
| The change | `language_sync` in `ft-launcher-win/src/app.rs` | Called where the settings are applied, so an import and 恢复默认 change it as the row on 常规 does |
| The check | `crates/ft-common/tests/texts.rs` | Reads the sources: a text in one language only, or Chinese left in the English, fails |

- **An update changes no language (2026-12-29).** Versions before 0.12 had only Chinese and no setting, so 跟随系统 turned
  them English on any other Windows. `setup::keep_language` sets 简体中文 there, before the first text of a start, where the
  setting is still 跟随系统 and a version before 0.12 ran on this data folder: the folder is older than 0.12.0, or the
  `update: version` line of a start in `launcher.log` or `launcher.log.1` names one. Where neither says so, nothing is
  changed. It looks once: `language-kept` in the data folder is written after it, on a first install too, and what the
  person chooses from then on holds. The installer finds the same (`only_chinese_before`, `OnlyChineseBefore` in the
  script), so it comes up in the language that will be used.
- **One thread, one language.** A thread keeps the language of its first text until it asks again (`lang::follow`), so a
  sentence made of parts never mixes two. The window's thread changes with the setting; a worker that lives on follows
  between two jobs.
- **Texts are made as they are drawn.** What is kept is what happened, not its sentence, so an open window has no words of
  the other language after the change. What was already said stays as it was said: a notice that is up, a prompt that is open,
  and the log, which is Chinese in either language.
- **Nothing typed is lost.** The fields keep their text; only their placeholders change.
- **What finds a thing does not change.** Names, aliases and pinyin of both languages find it in either, and pins and
  use counts go by its id.
- **The names of fixed places** (全部笔记, 未分类, 最近删除) are refused in both languages for a new folder. A folder that
  had such a name before is kept and shown as it is.
- **The screenshot program** is a process of its own. It gets the language as it starts and again with each change.
- **Not translated:** the names of apps and files, what the person wrote, Windows' own dialogs and errors, and what a plug-in says.

## 18. The pages are made of rows (2026-12-31)

The owner's request: the settings pages were hard to read and to use, and the page of an extension (`docs/08-plugins/native.md`),
made two days before, was the look to follow. Every settings page is now cards of rows, `Item::Group` in
`crates/ft-ui/src/centre/setting.rs`, made with the helpers of `crates/ft-launcher-win/src/centre/kit.rs`.

- **One setting, one row.** The name and one short line on the left, the control at the end. Rows that are about one thing
  share a card, and the card has a name when there is more than one. What is wrong stands on the row it is about, not under the card.
- **The control says what kind of answer there is.** A switch for on and off; up to four short words side by side; a menu for
  more; a small picture for each look (主题模式, 固定区样式); a card per answer where each needs a sentence of its own
  (输入窗宽度, 动画帧率, the range and the tier of 搜索文件). A hotkey is drawn as its keys and recorded by a click on them.
- **恢复默认 is there only when there is something to undo**, a small button on the row. It was on every row.
- **Nothing is swapped for grey text.** A setting that cannot be used now keeps its row and its control, off, and the card says
  once what turns it on.
- **What cannot be taken back stands last and in red**, with what it would remove on the same row, and still asks.
- **A setting found by the search is brought into sight** and lit for a moment (`Scene::seek`), as its page can be longer than the window.

## 19. Crash records (REQ-455, REQ-456, SAFE-414; 2026-12-31)

| Part | Where | What |
| --- | --- | --- |
| What a record is, the report, the module list | `crates/ft-common/src/crash.rs` | Pure, with its tests. A note has no field for the text of an error, so none can be kept |
| Noting a failure | `crates/ft-win-common/src/crash.rs` | A panic hook and a filter for unhandled exceptions, in all three programs |
| The records and the line | `crates/ft-launcher-win/src/app/crashes.rs` | `crashes/records.json` in the data folder; the line in the input window's bar |
| The page | `crates/ft-launcher-win/src/centre/more.rs` | 崩溃记录 and 反馈问题 on 关于 |

- **A failing program only writes a note**, a small text file in `crashes/`. The main program takes the notes into the
  records at its start, and whenever 关于 or 数据 is looked at. `ft-screenshot` and `ft-files` are told the folder, the
  version and that of Windows in their command line (`--crash-notes`); started by anyone else, they note nothing.
- **Ended or went on.** The panic hook runs before anybody knows whether the panic is caught, so a note does not decide it.
  Beside the notes of one run stands one more file, `<when the run began>-<process>.run`, made before the first note. That
  run alone writes it, and holds it open as long as it lives. It gets the numbers of the notes the run went on after:
  `guarded` says so at once (`crash::caught`; whoever else catches one in a thread that does not end soon after has to as well); a panic of any other thread ends no program by itself, so there the end of the thread says
  it, two seconds later. A clean end adds `well`
  with how many notes there were, and all panics before that were caught. One that
  cannot unwind is reported a second time by the core library: then `ended` and its number say so, whatever was said before.
- **How the notes are read** (`collect`). While a run lives, only what it says it went on after is taken; the rest waits.
  Once it is over, at most one of its notes is what it ended with: the exception, else the main thread's first panic nobody
  caught, else the last of another thread. All others went on. If a note of an ended run cannot be read or understood, all of that
  run waits. The run's file goes after its last note. 清空日志 removes the notes of a run that lives too, and only leaves its file.
  Where another note of the run cannot be removed, the one it ended with stays as well, so what is left keeps its meaning.
- **A note goes once the records are written.** `records.json` also names the notes in it whose files could not be removed
  yet (`taken`), so a note is neither lost nor counted twice, whatever fails in between. While the file is there and
  cannot be read, nothing is written and no note is taken; the next look tries again. A record is not said to be deleted
  while such a note is still there.
- **Only a file named as a note or a run's file is** (a note: `<when the run began>-<process>-<1 for the main thread>-<number>-<when it was>`) that also begins as one is taken or removed;
  anything else in `crashes/` stays. `records.json` is held to the same limits as a note when it is read,
  and one of a later version stays as it is until 清空日志.
- **What it does not guard against** (the product owner, 2026-12-31): somebody who puts things into `crashes/` on purpose, such as
  a link or a junction to another place, or swaps a file at the moment it goes. Whoever can do that has the person's rights
  and needs no help from this program.
- **Which is the later** is told by the clock, to its last digit, which stands in the name of a note. After the clock was set
  back the record may keep what an earlier failure said, and the line may not come again for a later one; it still counts.
  Nothing is done about that (the product owner, 2026-12-31): keeping count of such changes in three programs and beside
  the records cost more than it was worth.
- **An unhandled exception** is noted by a thread made at the start, since the failing one may hold any lock. The failing
  one waits for it for two seconds at most; then the program ends as it did before, Windows' own error reporting included.
  A filter that was there before is asked first: where it lets the program go on, nothing failed.
- **The version of Windows** is the one it shows (`ver`), also in 复制诊断信息. Until 2026-12-31 that took it from `kernel32.dll`,
  which stays at an earlier build where an update only switches on what was there. The launcher reads it from the registry and
  tells the other two programs.
- **Limits:** 48 calls in a note, 100 notes a run of what it went on after (one beyond these goes as soon as it is known that the run went on after it), 64 KB read of a note, 1 MB of what a run said (with more, its notes wait for 清空日志), 20 records, 30 days. The address of a report is at
  most 7000 characters: the last calls go until it fits, and the page shows the text after that. Windows handed an address of
  8000 characters to the program for it whole (tried 2026-12-31 on Windows 11).
- **The line** shows in the first input window a person calls up after the main program ended by its own failure, as long as
  that window is up, and in no other. That it was told is kept as soon as a frame had it. It has no place over an open
  extension, a question, or an update that is under way, just in or failed, and then waits for the next window. With 意外退出后提示 off, what happened until then is
  not told later either.
- **What no record is made of:** what ends a program without either hook running (Task Manager, a power cut, the end of
  the session), a failure before the data folder is known, and Windows' fast fail, which skips the filter on purpose.
- **The names a report may hold** (`KNOWN`), compared without regard to case and always written as here. Any other module is
  「其他模块」, its real name shown on this computer only.
  - FinalTools: `finaltools.exe`, `ft-screenshot.exe`, `ft-files.exe`
  - Windows: `advapi32.dll`, `bcrypt.dll`, `bcryptprimitives.dll`, `clbcatq.dll`, `combase.dll`, `comctl32.dll`, `comdlg32.dll`, `coremessaging.dll`, `coreuicomponents.dll`, `crypt32.dll`, `d2d1.dll`, `d3d10warp.dll`, `d3d11.dll`, `d3d12.dll`, `d3d12core.dll`, `d3dcompiler_47.dll`, `dcomp.dll`, `dwmapi.dll`, `dwrite.dll`, `dxcore.dll`, `dxgi.dll`, `gdi32.dll`, `gdi32full.dll`, `imm32.dll`, `kernel32.dll`, `kernelbase.dll`, `mf.dll`, `mfplat.dll`, `mfreadwrite.dll`, `mmdevapi.dll`, `msctf.dll`, `msvcp_win.dll`, `msvcrt.dll`, `ntdll.dll`, `ole32.dll`, `oleaut32.dll`, `propsys.dll`, `rpcrt4.dll`, `sechost.dll`, `shcore.dll`, `shell32.dll`, `shlwapi.dll`, `textinputframework.dll`, `twinapi.appcore.dll`, `ucrtbase.dll`, `uiautomationcore.dll`, `user32.dll`, `uxtheme.dll`, `win32u.dll`, `windows.storage.dll`, `windowscodecs.dll`, `winhttp.dll`, `ws2_32.dll`
  - Display drivers: `amdxc64.dll`, `amdxx64.dll`, `atidxx64.dll`, `igc64.dll`, `igd10iumd64.dll`, `igd10um64xe.dll`, `igd12umd64.dll`, `nvldumdx.dll`, `nvoglv64.dll`, `nvwgf2umx.dll`
  - Input methods, security programs, recorders and overlays: `aswhook.dll`, `discordhook64.dll`, `gameoverlayrenderer64.dll`, `graphics-hook64.dll`, `rtsshooks64.dll`, `sogoupy.ime`, `sogoutsf.ime`, `sysfer.dll`
- **To make it fail**, for K-470 to K-476. In a build with `desktop-tests`, send the launcher's window `WM_TEST_CRASH`
  (`WM_APP + 0x52`): wParam 1 is a failure it goes on after, whose error text is `secret-words`; 2 ends the program with an
  access violation. The screenshot program ends at its next start after `WM_TEST_SHOT` 7 with lParam 1. In a normal build,
  a thread started from outside at an address that holds no code does the same as 2. `tests/desktop/crashes.rs` goes through them.

## 20. Running status and problem reports (REQ-461 to REQ-466, SAFE-416, SAFE-417; 2027-01-01)

| Part | Where | What |
| --- | --- | --- |
| The rules | `crates/ft-common/src/health.rs` | Pure, with its tests: the four states, what a rest is, the clue, what a record holds and its text, how many are kept |
| Reading a process | `crates/ft-win-common/src/usage.rs` | Memory, processor time, what the memory is made of; `child.rs` has every process of a job |
| A plug-in over its life | `crates/ft-launcher-win/src/app/plugins/watch.rs` | When it rests, what it has then, how it ended |
| The main program, the file search, the file | `crates/ft-launcher-win/src/app/health.rs` | `health/records.json` in the data folder, and what the page is told |
| The page | `crates/ft-launcher-win/src/centre/running.rs`, drawn in `crates/ft-ui/src/centre/usage.rs` | The list, a page for each, the records |

- **Two numbers, each for its own question** (revised 2027-01-02). What is shown as in use is the private working set, the Task
  Manager's number, and the limit is compared with that. What a program only reserved (`PrivateUsage`) takes no physical memory
  from anybody: the main program had 165 MB of it with 40 MB in use. It is looked at for one
  thing, whether it keeps rising from one rest to the next, which Windows taking memory away for somebody else would hide from
  the other number. The page of each part shows both and says why they differ.
- **What keeps rising** is counted for one process (`Climb`): at most one reading a minute, a step is more than half a megabyte,
  at least five of them and more than the limit in all. Five readings in a row without a step begin it again, and so does a
  fall. A cache that fills up once is none. It is 偏高 alone, and makes no record.
- **With every window put away** the main program's use falls within a second, from about 80 to 35 MB (release build, 2027-01-02),
  so the minute it is waited for is long enough.
- **No clock runs for it.** A plug-in is judged on its own thread when its rest has lasted a minute, when the input window is
  called, and while the page shows. The main program is read as one of its windows comes up after all of them were away for a
  minute, before that window has taken memory. The file search is read when it says how it stands. Only the page has a timer, of
  two seconds, and it reads nothing while the window is minimised.
- **Everything of a plug-in counts**, as its job has it: the programs it started and that end with it.
- **A plug-in's history goes on over its processes.** What one did before it ended by itself is in the record of the next, or
  a failure at the start would never have a history.
- **The minute begins with the page and goes with it.** A pause of more than ten seconds (the window was minimised) begins it
  again: bars side by side are two seconds apart, and would say otherwise.
- **A moment chosen is the whole page's**: the total, the shares and the list. The sentence at the top and the unhealthy ones
  under it stay as they are now, since a button there acts now.
- **The colours are of a part, not of its place in the list**, so that no colour changes its meaning as the list is sorted again.
  Past seven the rest is one, 其他.
- **Restarting one that runs only with its panel** leads to the input window with it up, as that is the only place where it runs.
- **A record is frozen as it is opened**: how long ago things were is counted from then, so that what is read, and what is
  copied a minute later, are the same to the letter.
- **A plug-in's own error text** is offered with a record only if the last line of `crash.txt` says that this very process ended with it, which the development kit writes as that happens ([08](../08-plugins/native.md), section 3): any other text may be about something the plug-in went on after. Plug-ins built with an older kit have no such line, and their text is not offered until they are built again. When it was written and a digest of it are noted in the record (and not shown), and the text is offered only while the file still has both.
- **The name of a plug-in's own program** is read from its folder again as the records are loaded; a name in the file that is neither that nor on the list is not taken. Once the plug-in is removed its records say 它自己的程序.
- **The file** is written whole and swapped in. One of a later version, or larger than any of this one's, is never written over, until 清空日志. What was being looked into at 清空日志 is not written after it. A single record that
  cannot be read takes none of the others along.
- **Limits:** 20 records, 30 days, 50 steps. The place of a failure and its calls are not there yet: the development kit has to
  note them first, and the record says so.
- **How K-499 is measured.** With `--state-file` the log is on. Every window is put away, and for 10 minutes the processor time
  of the main program and of its plug-ins is read from outside at the start and at the end; no reading of use may begin in
  between. What begins one is listed above, and none of it is a timer: `grep -n "STATUS_TIMER" crates/ft-launcher-win/src/centre/mod.rs`
  shows the one there is, on only while the page shows.
