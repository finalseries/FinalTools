# 15-shots: finding screenshots and recordings (2026-12-31)

`specs/15-shots.md` in parts that can be written side by side. The types between them are in the code already.

| Part | Where | What |
| --- | --- | --- |
| A | `ft-shots-core` | Class, own records, query, index, texts |
| B | `ft-shot-core::wire`, `ft-screenshot`, `ft-launcher-win::app::shot` | The extension tells what it saved, copied and recorded; the host calls `app::shots::made` |
| C | `ft-clip-core`, `ft-clip-win` | The writer, the web flag and the own record on image items |
| D | `ft-screenshot::reader` | `ft-screenshot.exe --read-pictures`: text and thumbnails (`ft-shots-core::wire`) |
| E | `ft-launcher-win::shots`, `::app::shots` | Folders and their changes, records on the drive, encrypted texts, when to read |
| F | `ft-launcher-core::{shots,session}`, `ft-launcher-win::app::{scene,row_icons,test_state,history}`, `ft-ui` | The rows, their thumbnails, menus and use, the line of REQ-1518 |
| G | `ft-launcher-win::centre::shots`, data page, backup | Settings |

## Decisions

- **No new program.** The reader is a second way to start `ft-screenshot.exe`: the installer has it already, and it is there
  while the extension is disabled. It ends when its input ends. The host starts it for work and lets it go 20 seconds after.
- **One thread finds.** It has the index, the records and the texts. The window's thread only sends and receives.
- **The clipboard history keeps the own record of its item.** So the record goes when the item goes. The sequence number of
  the clipboard says which item a copy became. `ft-screenshot.exe` as the writer proves nothing: it copies pinned pictures
  that are no screenshots.
- **The program in use travels with the capture.** `Run` carries its name to the extension and comes back with what was made,
  so several open result windows do not mix.
- **Texts are in drawers.** Each holds many texts and is encrypted (DPAPI) as a whole: one call for each picture would be too slow at
  5,000. They are in memory from the first search until the input window hides. Deleting one writes its drawer anew.
- **Settings** are `ShotSearch` in `settings.json`; records and texts are in `<data>\shots`, which no backup reads.
  The folders added are 100 at most, each a full path on a drive or a share. A file changed by hand that breaks this, or
  names no language tag, resets the group as any other value that cannot be (04's REQ-408).
- **The data page** counts the files in `<data>\shots` when it is opened and after each clear, as it does with the log.
