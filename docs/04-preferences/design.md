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
| K-431 reference | The launcher hidden 6.5 s after the open's own warm-up: a summon, the query `shezhi` shown and drawn, hidden as a user would | The query's drawing is 01's and stays for the process's life (no release at a hide), so it belongs in the reference, not in what the settings window leaves. The empty baseline (summon and Esc, 6.5 s) is still measured and printed beside every reading. |
| K-431 fallback time | 10 s after the settings window closes | The segment heap gives freed memory back; the launcher's own tests settle in 4.5 s (history) and 6.5 s (launcher). 10 s leaves margin. |
| K-431 line | At most the reference plus 6 MiB, raw private bytes against raw private bytes, 10 s after closing; asserted for the four samples after the first close and for each later cycle's reading | The owner's ruling after evidence round 2. 6 MiB takes in the swing of the 932,576-byte heap blocks (5 to 8 seen) plus what the settings window keeps (the worst reading seen was the reference + 4.50 MiB) and stays well under the open window's peak and the 50 MiB limit. No block count is subtracted in any pass condition: that block size is tied to the current DPI and the system's implementation. 3 MiB (after evidence round 1) and 1.5 MiB (S2's estimate before any measurement) are replaced. |
| K-431 limit | At most 50 MiB of private bytes at every reading | Section 9. |
| K-431 objects | GDI and USER after each later open and close no higher than after the first | The first open adds GDI objects once (9 to 17 on the desktop, in both rounds); later opens and closes added none. |

The desktop test `k431_after_closing_settings_memory_falls_back` measures them. It takes the empty baseline, then the
reference after the query, opens the window, walks every page, closes it, waits the fallback time and samples the
private bytes four times, 1 s apart. It then opens and closes the window until there have been five cycles; after each
close GDI and USER are read as long after it as sample one was after the first, then a report. The line and the limit
are asserted for the four samples and for cycles 2 to 5, GDI and USER for cycles 2 to 5, and every reading is collected
before the test fails. One line per cycle prints GDI and USER, the private bytes against the reference and the baseline,
the heap blocks of 932,576 bytes, the largest block size, the threads and the region outside the heaps that the open
grew, each reading with its own time, with a summary of the changes from cycle to cycle. Each reading also prints a
diagnostic, compared with nothing: the change against the reference with the change in those blocks taken out. A figure
the report does not give is printed as unavailable, with the reason, and named in the summary, as is a report that could
not be saved. The memory probe's full report at each step is saved outside the repository.

Measured on the desktop (private bytes, at 144 DPI; "without the blocks" is the change against the reference less the
change in 932,576-byte blocks, a measured observation and not a criterion):

| Point | Evidence round 1, at `6ce77c4` | Evidence round 2, at `ff34e19` |
| --- | --- | --- |
| Empty baseline | 7,901,184 | 7,897,088 |
| Reference after the query | 15,269,888, 5 blocks | 17,985,536, 8 blocks |
| Window open, every page walked | 25,161,728, 5 blocks | 25,837,568, 6 blocks |
| Samples 1 to 4 after the first close (10.0 to 13.2 s) | 17,014,784 to 17,022,976, 5 blocks: reference + 1.66 to 1.67 MiB, the same without the blocks | 17,813,504 to 17,821,696, 6 blocks: reference − 0.16 MiB; without the blocks + 1.61 to 1.62 MiB |
| Cycle 2 | 19,988,480, 8 blocks: + 4.50 MiB; without the blocks + 1.83 MiB | 18,821,120, 7 blocks: + 0.80 MiB; without the blocks + 1.69 MiB |
| Cycle 3 | — | 19,058,688, 7 blocks: + 1.02 MiB; without the blocks + 1.91 MiB |
| Cycle 4 | — | 17,195,008, 5 blocks: − 0.75 MiB; without the blocks + 1.91 MiB |
| Cycle 5 | — | 16,932,864, 5 blocks: − 1.00 MiB; without the blocks + 1.66 MiB |
| Threads, cycles 1 to 5 | 31; 33 | 28; 31; 33; 33; 31 |
| GDI, USER | (9, 18) before the first open; (17, 18) after it and after the second | (9, 18) before the first open; (17, 18) after it and after every later one |

The 932,576-byte blocks swing between 5 and 8 from run to run and from cycle to cycle: the same query at the same DPI
left 5 in round 1 and 8 in round 2, which is why the two references differ by 2.6 MiB. With their change taken out,
every reading after a close sits at the reference plus 1.61 to 1.91 MiB, with no growth over the five cycles of round 2
(the cycles alone: + 1.62 to + 1.91 MiB). The region outside the heaps that the open grew held at 3,395,584 bytes in
every cycle.
