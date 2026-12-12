# 04-preferences: design

This document records the design of 04-preferences as it is built, PR by PR. Requirements are named by the ids
`specs/04-preferences.md` gives them. PR 1 built the settings store; PR 2 adds the settings window, the named action
设置 that opens it, and the page for 01's settings.

## 1. The settings window (PR 2)

| Part | Where | What |
| --- | --- | --- |
| The window | `ft-launcher-win/src/settings/mod.rs` | An unowned top-level window, class `FinalTools.Settings`, title `FinalTools 设置`, with a taskbar button (REQ-402). One at a time; closing destroys it. Created on the first run of 设置, never at start. |
| The pages | `settings/page.rs`, `settings/launcher.rs` | A list of pages beside the page shown. A page is an enum variant; PR 2 has one, 输入窗, which holds 01's settings (REQ-409). |
| Geometry | `settings/layout.rs` | Pure: the window centred on the input window's monitor at a client area of 720 × 460 DIP, clipped to the work area less 12 DIP; two columns, or one when the page is narrower than two columns of 240 DIP. |
| Controls | `settings/controls.rs` | Classic user32 controls: owner-drawn lists for the choices, one-line edits for the numbers, labels, and owner-drawn switches for on and off (section 3). |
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
| K-431 reference | The launcher hidden 6.5 s after the open's own warm-up: a summon, the query `shezhi` shown and drawn, hidden as a user would; read twice, as it is and with the drawing factory replaced | The query's drawing is 01's and stays for the process's life (no release at a hide), so it belongs in the reference, not in what the settings window leaves. The empty baseline (summon and Esc, 6.5 s) is still measured and printed. |
| K-431 fallback time | 10 s after the settings window closes | The segment heap gives freed memory back; the launcher's own tests settle in 4.5 s (history) and 6.5 s (launcher). 10 s leaves margin. |
| K-431 line | The reading with the drawing factory replaced at most 3 MiB above the reference read the same way; asserted for the four samples after the first close and for cycles 2 to 5 | The owner's ruling after the stopped gate, replacing "+6 MiB raw". Replacing the factory lets go of the software rasteriser's per-worker scratch, whose number no condition can bound (below). With that scratch's change taken out, every reading after a close sat at the reference plus 1.61 to 2.06 MiB in three runs on the desktop. No block size is in any condition. |
| K-431 limit | At most 50 MiB of private bytes in every reading as it is | Section 9. These are the real resident figures. |
| K-431 objects | GDI and USER after each later open and close no higher than after the first | The first open adds GDI objects once (9 to 17 on the desktop, in all three runs); later opens and closes added none. |

**Why two readings.** The input window draws through a Direct2D render target of the software type (01's `render.rs`).
Its software rasteriser draws text on the system thread pool's workers, and the Direct2D factory keeps a heap block of
932,576 bytes for each worker that drew, plus one of its own; replacing the factory gives them back at once. 02 recorded
this in its phase 6b (`docs/02-clipboard/design.md:211-230`, the comment on `Renderer::release_at_history_hide`). Their
number is set by the last frame with text: in the second desktop gate, at `2e613f1`, the reference after the query held
4 of them and cycle 4 held 9, so cycle 4 read +6.51 MiB against the reference and crossed the +6 MiB line then in force,
while with the blocks' change taken out it was +2.06 MiB. No bound on their number was found. The settings window makes
none: it draws with user32 and GDI and creates no Direct2D object; the blocks change at each open because the test opens
it through the input window, which draws the query first. So K-431 reads every point twice: first as it is, for the real
resident figures and the 50 MiB limit, then at once after the factory is replaced through a test-only command, for the
line.

Measured only on a private window station (a probe built from the launcher's own `Renderer`, not committed; station
figures, not the desktop's): the blocks are not Rust allocations (a counting allocator saw no request of that size or of
400 KB or more); their size stays 932,576 bytes at 640 × 232 px at DPI 96 and at 1920 × 1080 px at DPI 192; each frame
leaves as many as its text drawing used (the query's four lines 2 to 6, forty long lines up to 12, a frame with no text
exactly 1); 52 s without a frame frees none; replacing the factory frees all of them at once, and a new factory's frames
with no text leave none.

**The test-only command.** `WM_RENDERER_RELEASE` (`WM_APP + 0x36`) is declared in `memprobe.rs` and handled beside
`WM_MEMPROBE` in `app.rs`; both exist only in the desktop-tests build (`#[cfg(feature = "desktop-tests")]`). It calls
the existing `Renderer::release_at_history_hide` and answers 1 plus the microseconds that took, or −1 with no renderer;
the test fails, saying which, on no answer or on −1. The release build, an ordinary build and 01's own release at a hide
from the history mode are unchanged. After a replacement the factory is cold: the next summon's first frame makes the
rasteriser's state again, about 4 ms more as 02 measured.

The desktop test `k431_after_closing_settings_memory_falls_back` takes the empty baseline, then the reference after the
query, read twice, opens the window, walks every page, closes it and waits the fallback time. It reads four samples, the
first at 10 s and then about 1.2 s apart, and opens and closes the window until there have been five cycles, each read
as long after its close as sample one was. At each point the first reading is at that time and the second about 0.1 s
later. The limit is asserted on the first readings, the line on the second, GDI and USER for cycles 2 to 5, and every
reading is collected before the test fails. Printed and never compared: the count of the rasteriser's blocks before and
after each replacement and the time it took, the change against the first reference with the blocks' change taken out,
the threads, the region outside the heaps that the open grew, and a summary from cycle to cycle. A figure the report
does not give is printed as unavailable, with the reason, and named in the summary, as is a report that could not be
saved. The memory probe's full report at each reading is saved outside the repository. The readings with the factory
replaced have not yet been taken on the desktop; the next evidence round takes them.

Measured on the desktop, readings as they are (private bytes, at 144 DPI; "without the blocks" is the change against the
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
