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

## The host side (part E)

- **Three threads.** `shots` has the index and the texts and answers. `shots-files` asks the drives, which may take long, and has the
  own records. `shots-watch` only waits for Windows, so that it can let go of a folder at once.
- **A watched folder can be moved.** Windows refuses to rename a folder while one in it is open, as a watched one is. Each watched
  folder has an opportunistic lock on it: Windows says when somebody needs the folder, it is closed, and the other program goes on. It is looked
  for again a second later. Drives without such locks (FAT, most network folders) are not watched but read once a minute,
  and when the input window opens. So are drives that may be taken out (removable ones, and disks on USB, FireWire or an SD slot): an
  open folder would keep Windows from letting them go.
- **A folder is read once.** After that only the names Windows tells of are looked at. A folder that is not there is waited for by watching the
  nearest one over it.
- **Lost files.** A record knows its file by its number on the drive. Its SHA-256 is worked out later, in parts of 4 MB and never during a
  recording. When a file is gone from its drive, files of the same size are compared with it.
- **Texts of a drive that is not there are kept.** All others that no picture has are deleted 5 seconds after a change.
- **Desktop tests have places of their own.** In a build with the feature `desktop-tests` the environment variable `FT_SHOTS_PLACES` names a
  folder, and `Screenshots`, `Screen Recordings` and `Captures` in it stand in for those of Windows. 保存文件夹, 录屏文件夹 and added folders count
  only when they are in it too; the settings show them all the same. When it names nothing usable there are no places at all. Files FinalTools
  saves during the run are found wherever they are. A release build does not know the variable.
- **Three readers.** A text can take half a minute and a row waits for its thumbnail, so each has a process of its own, and so has the
  whole picture that somebody asked to copy: it is given up after 3 seconds. Each ends 20 seconds after its last work. After six
  failures in a row it is tried again every ten minutes.
- **A found picture is pinned from its file**, or from the pixels the clipboard history keeps, and never by way of the clipboard. The own
  record goes with it, so a pin of a screenshot copied again stays a screenshot. A WebP picture can be pinned from here;
  the files a person opens in the extension stay as 11's SC-REQ-907 has them.
