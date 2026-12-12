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
prompt, and a summon over it makes it the origin. While it opens it counts as the program's own.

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
| K-431 target after close | At most the hidden baseline plus 1.5 MB, and at most 50 MB | The baseline is the launcher hidden after its own 6.5 s settle; 1.5 MB is S2's line, as PERF-208 uses. A later open and close adds no GDI or USER object. The first open leaves one GDI object for the process's life, measured on a private desktop; the window class takes the shared small system icon, so no copy of it stays. |

The desktop test `k431_after_closing_settings_memory_falls_back` measures both: it opens the window, walks every page,
closes it, waits the fallback time, then samples the private bytes four times, 1 s apart. It then opens and closes the
window once more and checks that the GDI and USER counts are no higher than after the first close. Every sample is taken before the test fails, and the memory probe's full report at each step is saved
outside the repository, so a failing run names what holds the bytes. After the baseline the test also runs the open's
own warm-up (the query `shezhi`, which in the test's empty index shows action lines only, drawn and then hidden) and
takes a second reference 6.5 s later; each sample is printed against both, and the 1.5 MB line uses the hidden
baseline. After the second close, the report and the GDI and USER counts are taken at the same times as after the first.
