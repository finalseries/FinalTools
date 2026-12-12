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
| K-431 fallback time | 10 s after the settings window closes | The segment heap gives freed memory back; the launcher's own tests settle in 4.5 s (history) and 6.5 s (launcher). 10 s leaves margin. |
| K-431 target after close | At most the reference plus 3 MB, and at most 50 MB, 10 s after closing | The reference is the launcher hidden 6.5 s after the open's own warm-up: a summon, the query `shezhi` shown and drawn, hidden as a user would. The query's drawing is 01's and stays for the process's life (no release at a hide), so it belongs in the reference, not in what the settings window leaves. On the desktop the settings window left about 1.75 MB above that reference, flat over the four samples, and its region and the GDI and USER counts held still over a second open and close; 3 MB leaves room over that. 1.5 MB, S2's line, was an estimate made before any measurement. The empty baseline (summon and Esc, 6.5 s) is still measured and printed beside every sample. The first open adds GDI objects once (8 on the desktop); a later open and close adds none. |

The desktop test `k431_after_closing_settings_memory_falls_back` measures both. It takes the empty baseline, then the
reference after the query, opens the window, walks every page, closes it, waits the fallback time and samples the
private bytes four times, 1 s apart; each sample is asserted against the reference plus 3 MB and 50 MB and printed
against both the reference and the baseline. It then opens and closes the window until there have been five cycles.
After each close GDI and USER are read as long after it as sample one was after the first, then a report, and one line
per cycle prints GDI and USER, the private bytes, the heap blocks of the size that grew in the first evidence round, the
threads and the region outside the heaps that the open grew, each reading with its own time, with a summary of the
changes from cycle to cycle. Those memory figures are printed, not asserted; a figure the report does not give is
printed as unavailable, with the reason, and named in the summary, as is a report that could not be saved. GDI and USER
after every later cycle must be no higher than after the first. Every measurement is taken before the test fails, and
the memory probe's full report at each step is saved outside the repository.

Measured on the desktop (the latest evidence round replaces these figures; private bytes, at 144 DPI):

| Point | Figure |
| --- | --- |
| Measured in | evidence round 1, at `6ce77c4` |
| Empty baseline | 7,901,184 |
| Reference after the query | 15,269,888 |
| Window open, every page walked | 25,161,728 |
| Samples 1 to 4 after the first close (10.0 to 13.2 s) | 17,014,784; 17,022,976; 17,018,880; 17,022,976 (reference + 1.74 to 1.75 MB) |
| After a second open and close (13.2 s) | 19,988,480 (+2.97 MB, three more heap blocks of 932,576 bytes and two threads) |
| GDI, USER | (9, 18) before the first open; (17, 18) after it; (17, 18) after the second |
