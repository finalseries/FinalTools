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

Seen in one run only (evidence round 3): `d3d10warp.dll` was absent from every reading taken after a replacement before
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
