# 14-files: finding files by name (2026-12-30)

`specs/14-files.md` is built in parts:

1. `ft-files-core`: everything that needs no operating system.
2. `ft-files`: the program that reads the drives, follows their changes and answers searches (`ft-files.exe`).
3. Files among the results of the input window: which show, where, what can be done with them.
4. FinalTools starts the program, asks it and draws with the icons. The choice is in `settings.json`, but no page has it
   yet, so nothing is searched. The installer does not have the program yet.
5. The settings and the notice after an update; then the installer.

## 1. Where things are

| Module of `ft-files-core` | What |
| --- | --- |
| `rules` | The range, the added and excluded folders, the secondary places: whether a folder is searched, and its zone (personal, usual, secondary) |
| `name` | How one name is kept: any Windows name, back exactly as it was |
| `kinds` | Which kinds of files have a date, and which of a file's dates counts |
| `query`, `reading` | What was typed, whether a name answers it and how well, which characters to mark |
| `scan` | Finding places in a block of names |
| `pack` | The packer |
| `block` | Blocks, their filters, the free space of the store, the work on one block |
| `index` | The folder table, taking in what a folder has, another range or tier |
| `search` | One search on several threads |
| `save` | The index in a file |
| `tier` | What each tier may use, the recommended one |
| `wire` | What FinalTools and `ft-files.exe` say to each other |

| Module of `ft-files` | What |
| --- | --- |
| `win` | Folders, drives, the change journal: all that is asked of Windows |
| `engine` | The threads: what is read when, following changes, saving, answering |
| `main` | Messages in, messages out |

## 2. Names without a record for each

The owner's computer has 16 million names. A record for each would cost more than the names. So a file is only its
name, in a block of 256 KB, and only folders have a record (32 bytes).

- The names of one folder stand together as a *run*, after a header with the folder's number and a count.
- A hit finds its folder by going back to the header.
- When a folder changes, all of it is read again and written as a new run with the next count. The old run is dead: its
  count is no longer the folder's. A block more than half dead is written again without them.
- A folder that is moved or renamed keeps its record, so what is in it is not read again, unless a rule is about a path
  that goes through it (section 4).

**Dates.** A file of a common kind (`kinds::KINDS`) has when it changed last after its name: a tag and five bytes, in seconds
since 1601. Other files have none, so the dates cost 6 bytes for each file of those kinds only. The date is the later one of
when it was made and when it was written, as the folder says both (REQ-1450). A date more than a day ahead is left out. The
index knows which folders have such files, with a bit for each.

A block belongs to one zone. So the rank of a hit needs no look at the folder, and the personal names can stay in
memory while the rest is on the drive.

| Tier | Personal zone | The rest |
| --- | --- | --- |
| 极速 | As it is | As it is |
| 快 | Packed | Packed |
| 省内存 | As it is | Packed, on the drive |

Every full block is packed and written to the store once, whatever the tier. Another tier then only reads or drops:
the drive is not walked again.

## 3. Finding

- **As written.** The search compares bytes and ignores ASCII case. A name that folds to something else (full-width
  letters, `É`) is followed by its folded form, and the search looks at that.
- **By readings.** Only names that begin with a Han character can match (01, REQ-82). They are found by the byte after
  the tag, and their readings are looked up character by character. This needs no memory for each name. The answers are
  compared with those of `ft_common::matcher` in the tests.
- **Filters.** Each packed block has 4 KB that say which three-letter pieces are in it, and which beginnings of
  readings. A block that cannot have the word is not unpacked.
- **A kind** (REQ-1449). When nothing but `pdf` or `.pdf` was typed, the rank of such a file is its date, before every rank by
  name. The index has the date beside the name, so this costs no more than another search and asks the drive nothing.
- **Ranking** (REQ-1416) uses the name and the folder's number only, never the place in a block. So every tier gives the
  same order. When 200 better ones are known, a name that has the word somewhere inside is only counted.

## 4. Taking in changes

`Index::replace` takes what a folder has now and returns the folders to read next: new ones, and those whose zone is
another. Nothing in it waits for the drive. `Index::job` hands out the slow work on one block, `Job::run` does it
without the index, `Index::finish` brings the result back.

A folder missing where it was may have moved. It is only marked, and `Index::settle` takes it away with everything in it
when all changed folders have been read and it has turned up nowhere. Until then a search checks each hit: its folder must
have a path, and neither it nor a folder of that path may be excluded. So the number of hits is right in between too.

Rules can name a path deep down, such as `C:\new\project\private`. A folder on such a path is marked when it is read. When
a marked folder moves, or one moves to such a path, it is read again, and so on down that path only.

A folder the person excluded is left out with its own name. A secondary place outside the range keeps its name in the
folder it is in, but nothing in it is searched.

## 5. The files

- **The store** has the packed blocks. A free place is used again, but not one that the last saved table refers to.
- **An index from before the dates** is still good for searching. Every drive is read again behind it, and only then is it
  saved in the new form, so a sudden end begins that anew.
- **The table** has everything else, in pieces of 1 MB with a sum each. `Index::saved` is called when the new table is
  in the place of the old one. If the computer stops before that, the old table and its blocks are still whole.
- Damage gives an error, never a wrong answer or a panic. The index is then built again.
- When the drive is full, blocks stay in memory and in the table.

## 6. Decided here

- **Words in any order** are found as written only, not by readings. What was typed as a whole can match by readings
  with its spaces left out, as in 01.
- **A word begins** after anything that is not a letter or digit, where letters and digits meet, where Han and other
  letters meet, and at a capital after a small letter.
- **A match by readings** ranks with the names that begin with what was typed (01, REQ-86). Of two names of the same
  length, the one with the common reading comes first (01, REQ-47).
- **An added folder inside a secondary place** is searched and stays secondary. Secondary places inside it are left out
  when the range is 常用文件.
- **The number of files** is taken as 1.6 times the number of file records, because a file can have several names.

## 7. The program

A program of its own, so that a crash or a full memory does not touch the input window (SAFE-1405). FinalTools starts it
and talks to it over its standard input and output. When the input ends, it saves and goes (SAFE-1406). It has the
rights of the user and asks for no others.

**Threads.** The *keeper* decides what is to be done. *Workers* read folders and pack blocks: up to eight that give way
to every other program, and one that does not, for folders that changed. One thread answers searches. A worker gives way
only while it holds no lock. Otherwise a search would wait for a thread that waits for the whole computer.

**Giving way.** Workers have the lowest priority for the processor, and what they read is the first that Windows drops
from its cache. On a hard disk they give way for the drive too (Windows' background mode). Not on a solid state drive:
there Windows holds such a read back until no other program has used the drive for a while, and one often does. Measured
with 8 workers while another program read a page every millisecond:

| | names read in a second | the other program's reads: middle, 95%, 99% |
| --- | --- | --- |
| nothing is read | | 0.11, 0.18, 0.45 ms |
| background mode | 1,500 | 0.11, 0.19, 0.43 ms |
| lowest priority | 112,000 | 0.11, 0.35, 1.1 ms |

So on a hard disk that another program uses all the time, the first reading waits until that is over.

**Memory** that packing and searching gave back is still held by Windows for the program. A second after the last of
them it is let go of. The list of folders grows by a thirty-second part at a time, not to twice its size.

**Reading a drive.** The personal folders first, then the rest, each folder by itself, so that what has been read can be
searched. The place in the change journal is taken before. A folder is opened by its path and its number is compared,
which takes two thirds of the time that opening by the number takes.

**Following changes.** Windows writes in the *change journal* of an NTFS drive which file was created, deleted or renamed
and in which folder. The journal is looked at once a second. Each folder in which names changed is read again: the names
are never taken from the journal. A user without special rights can read it with
`FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`, which leaves the names out.

- Second names of a file (hard links) and changed rights are followed too.
- So is the content, for the dates: when a program that wrote a file closes it, the folder is read again if it has files
  with dates. Which file it was the journal does not say, as it leaves the names out, and asking would open the file.
- A file with a second name in another folder shows its new date only in the folder it was written through. NTFS keeps a
  date for each name and leaves the others as they are until the file is opened there, so reading those folders again
  gives the old date, in Explorer too (tried on 2026-12-31).
- A folder that changes all the time is read less and less often, at most every 30 seconds. A large one is slowed down
  sooner than a small one. One that changes now and then is read at once.
- When the journal does not go back far enough, the whole drive is read again. The old names can be searched meanwhile.
- When it happens twice within half an hour, or the drive has no journal, the drive is read every half hour, and the
  state says so (REQ-1427). On a drive that is not NTFS a folder's number is made from its path.

- A folder that cannot be read just now, because another program has it for itself for example, is tried again after 5
  seconds, then after 10 and so on up to half an hour. The saved index knows which ones these are.

**What is not read.** What a link leads to: it has its own place, or is on a drive that is not searched. A folder whose
names are kept elsewhere, because reading them would fetch them (SAFE-1402). The names of both are in the index. A folder
the person added is asked about in the same way before it is opened, and left out when there is no answer.

**Another choice.** A search waits until the choices made before it are in force, so that it never finds what was left
out just now.

**Open drives.** No folder of a drive stays open while there is nothing to do, so that a drive can be taken off.

**Files.** `index` has the table, `names` the packed names, and only one program at a time can open `names`. The index is
saved after the first reading, after another choice, every half hour if something changed, and at the end.

**Messages.** One JSON object after its length. None of the types with names or typed text can be printed (SAFE-1404).
The state has numbers only, and the letters of drives that cannot be followed.

**An old answer.** After a change the last search may have another answer. The program says so once for each answer, a
second after it at the earliest, and later when the search took long. So a drive on which something changes all the time
costs nothing while nobody asks. Of a file that turned out to be gone it reads the folder again and answers in any case,
because a drive that cannot be followed tells nothing by itself. It reads the nearest folder above the file that is still
the one the index has at that path: a link or a new folder may have taken the place. The answer comes when the folder is
read, however often it has to be tried.

## 8. In the input window

`ft_launcher_core::files` has what a file is among the results, `session` the rest. The host answers
`Effect::FindFiles` with `Event::FilesFound`.

**Asking.** Once for each text, while files are switched on, the window shows and nothing is attached. The first
question is for 9 and one for each entry that shows: 8 show, one tells whether there are more, and the others stand in
for those that show as entries already (REQ-1420). The number above all of them counts those too. 显示更多文件 asks again,
for 200 and one for each entry. After a change on the drives the session asks again and keeps what it has until the
answer comes. Every question has its own number, and an answer never replaces that of a later question. One to an
earlier question for the same text still shows, so that drives where something changes all the time do not keep the
files away.

**Late answers (REQ-1418).** Lines above the files stay where they are, and so does the selection when there are any
or when the person has moved it. Otherwise the first file is selected. A key pressed before the frame with the files
was on the screen is for what showed before them, which the session keeps: `Enter` opens what was selected there, also
a file that is not among those that show now, and an arrow moves from there. A click made before it does nothing where
another line stands now. The window reports that frame with `Event::FilesShown`, as it does for a confirm step.

**Another text.** The files of the text before go at once.

**Opening.** The path is passed on in UTF-16 as Windows gave it. The window has hidden by then and forgets the files,
so one that is gone does not stay. The window may show again before that is known: the file is then taken out, stays
out until an answer to a question asked after the search has looked at its folder. `Effect::FileGone` asks for that and
`Event::FileGoneKnown` says it is done; another change on the drives says nothing of this file (REQ-1424).
The notice is not written to the log (SAFE-1404).

**The date** of a file that has its place by it stands at the end of its line (REQ-1451), `Line::Dated`. It comes with the answer;
nothing is asked of the file.

**Not an entry.** A file has no key, so it cannot be pinned, be recent or be learned (REQ-1423).

## 9. Holding the program

`ft_launcher_win::files` starts `ft-files.exe`, from the folder FinalTools is in, on a thread of its own; `app::files` is
between it and the session. Nothing on the window's thread waits for it.

- **When it runs.** Only while a range is chosen (REQ-1401). `settings.json` has `files` with the range, the tier, the
  added and excluded folders and the secondary places; the range is `unasked` until the person chooses. A backup from
  before leaves the choice as it is.
- **When it ends by itself**, it is started again after 1 second, then 2, 4 and so on up to 5 minutes, and asked again
  what has no answer yet (SAFE-1405). What shows already is asked for once more, and a file that was gone is told of
  again. After three ends in a row within a minute each, the index is removed first, because it may be the reason:
  nothing is started with it even if it cannot be removed yet. A program that is missing or of another version does not
  count.
- **不搜索文件** ends it without saving. The three files of the index are removed. When one cannot be, the file
  `files.given-up` beside the folder keeps the rest from being used again, by the next FinalTools too. Nothing else in the folder is touched.
- **At the end** of FinalTools its input is closed. It has 5 seconds to save and is ended after that. It is in a job, so it
  does not stay either when FinalTools is ended from outside (SAFE-1406).
- **The log** has the state, the number of names and the sizes.

**Icons.** A file has the icon of its type and a folder the usual one. Asking the file itself would open it, which
SAFE-1402 forbids, and fetch it when it is in the cloud only (REQ-1419). So a program among the files has the general icon
of programs. The types are asked for again when the installed programs change.

## 10. In the settings

`ft_launcher_win::centre::files` is the page 搜索文件 under 设置 › 功能. The window lists it only when `ft-files.exe` is
beside FinalTools.

- **What it knows of the computer** comes from `ft-files.exe look`, which prints one message (`wire::Computer`) and ends:
  the memory built in, the drives that are searched and those that are left out, whether one is a hard disk, and how many names there are
  at most. That last number is the size of NTFS's own table, which any account may ask for through a folder of the
  drive; one record has up to 1.6 names on the computer it was measured on. It takes 0.05 seconds and is asked for each
  time the page is opened, on a thread of its own, because a drive that sleeps answers late. Until the first answer
  nothing can be switched on, since the recommended tier is not known.
- **Every option is a row** with what it does, for whom it is, what it costs and what a change to it brings (REQ-1430 to
  REQ-1432): `ft_ui::centre::Item::Offers`. A tier shows its limit (PERF-1404) for the number of names there are, and the
  one in use what it really takes. For 个人文件夹 no number shows before the folders have been read.
- **An edit** is made over the choice in effect, not over what the page showed, and is saved like any other setting.
- **恢复默认设置** takes the choice back too: nothing is searched and the index goes, as before the first choice.

## 11. The question in the input window

While nothing was chosen yet and `ft-files.exe` is there, an empty input window asks (REQ-1409): what is recommended, the
memory it takes at most, and three answers: 不搜索文件, 改选… (the settings page) and 开启.

- It has the room of two result lines over the bar, and the results get two fewer. With something typed, attached or
  opened it is not there.
- It takes no key and marks nothing: typing and Enter do what they always do.
- The computer is looked at once, at the start of FinalTools or when 恢复默认设置 took the choice back, so that the question
  is there with the window and not a moment later. Nothing is scanned for it.
- What was chosen is said in the bar for a few seconds, and the question does not come back.

## 12. In the installer

A first install asks as well (REQ-1408), in a step of its own after the files are in place: `docs/05-installer/design.md`. The names,
what is recommended and the memory come from the same functions as the settings page (`centre/files.rs`), the notes are
shorter (`app/setup_texts.rs`). What was chosen is taken over at the next start, before the file search is started, so
the question of section 11 does not show. A silent install chooses nothing, and FinalTools asks.

文件预览 stands under it, on beforehand (REQ-1443); with 不搜索文件 it is off and cannot be turned on, and another range brings back
what the person had. On, it is written as `plugin\tpreview` and comes from the store as the other plug-ins chosen there do, but it is tried
at every start and a failure is only logged. That line goes once the plug-in was here, however it came, or 预览文件 is off, so nothing
brings back what the person removed or declined. Off, it is `no_preview`, which turns 预览文件 off together with the range that
is taken over. An update, a silent install and a window closed at that step write neither: FinalTools asks beside the
first file (REQ-1442).

## 13. Measuring

`cargo run --release -p ft-files-core --example files-measure -- C:\ 30 12` reads names for 30 seconds at most, takes them in
twelve times and prints memory and times. `-- han 2` makes up two million Chinese names. It prints and leaves no names.

Measured on 2026-12-30 on the owner's computer (20 threads, 32 GB) while other builds ran. The times are the shortest
of several with 8 threads, without the wait for typing to pause and without drawing.

7.9 million names, read under `C:\Users` and taken in twelve times:

| | 极速 | 快 | 省内存 |
| --- | --- | --- | --- |
| Memory (allowed by PERF-1404) | 190 MB (242) | 55 MB (123) | 39 MB (59) |
| `report`, 6,828 found | 6 ms | 8 ms | 10 ms |
| `in`, 1.4 million found | 45 ms | 56 ms | 59 ms |

- The packed sizes are too good here, because `C:\Users` has a great many copies of the same packages. The whole drive
  is below.
- The drive's reads came from the Windows cache.
- Two million Chinese names, the search by readings: 60 to 170 ms in all tiers, without memory of its own.
- Taking in 2,000 changed folders: 4 ms. Looking for the folders that went, among a million: less than 60 ms. Packing
  the blocks they were in: 15 ms.
- The table for 7 million names: 37 MB, made in 0.17 s, read in 0.11 s.

`cargo build --release -p ft-files`, then `cargo run --release -p ft-files --example files-run -- all packed`, runs the
program over the drives of the computer: reading, searches from question to answer, how soon a new file is found, the
tiers, ending and starting again. It prints numbers only and removes its files.

Measured with it on the same day, on the same computer in use, its whole drive C: 16.4 million names in 2 million
folders. Read for the first time in 81 to 125 seconds. The times are from the question to the answer, the middle of nine:

| | 极速 | 快 | 省内存 |
| --- | --- | --- | --- |
| Memory a few seconds after the change of tier (allowed by PERF-1404) | 420 MB (478) | 212 MB (233) | 100 to 104 MB (102) |
| `report`, 22,355 found | 13 ms | 27 ms | 33 ms |
| `.json`, 585,000 found | 25 ms | 45 ms | 53 ms |
| `in`, 2.8 million found | 39 ms | 65 ms | 75 ms |

- A new file was found after at most 1.04 s, a deleted one was gone after at most 1.02 s (PERF-1403).
- Started again, the program answered after 1.1 s and had taken in what had changed by then.
- 省内存 started as such has 99 to 100 MB. 65 MB of them are the folders, 32 bytes each, and 8 MB a list of them by
  number.
- The index takes 189 MB on the drive. The times of 省内存 are with the drive's blocks in the Windows cache.

## 14. The preview

Section 2.6 of the spec. The input window has the place, a plug-in (`preview`, 文件预览) has the content. FinalTools never opens the
file itself: it knows only the path, the size and the date.

| Where | What |
| --- | --- |
| `ft-common::placement` | `PREVIEW_SURFACE`, `beside`: the window placed as before and as wide, larger down |
| `ft-ui::input_window::preview` | What stands beside the lines without the plug-in's window, `place`, where that window goes, and 信息 at its right |
| `ft-launcher-win::app::preview` | When there is a preview and of which file, the wait before it is asked for, installing the plug-in |
| `ft-launcher-win::app::plugins::preview` | The plug-in: whether there is one, its process, what it says of the file |
| `ft-launcher-win::app::hosted` | Its window put over the place, moved and hidden with the input window, as a panel's own window is |
| `ft-plugin-core` | `previews` in the manifest, `ToProcess::Preview` and `PreviewOver`, `FromPlugin::Preview` (`docs/08-plugins/native.md`) |

- **It comes and stays.** A file is selected and 预览文件 is on: the place comes. It goes with an empty box, a panel, a confirm step, an
  attachment, another mode or the window. Between those it stays, with nothing in it while no file is selected, so the window does not
  change its size with every arrow key.
- **Inside the window.** The window is as wide with it as without, whatever 输入窗宽度 is, and grows down only. The input row, a question and the
  bar keep the whole width. Between them the lines have 300 units of a window of 860, 268 of 760 and 230 of 640, and the place the rest. The lines are their names alone, and the bar says
  where the selected file is (REQ-1448).
- **What is known of the file** (信息, REQ-1447) unfolds at the right with Alt+I or from the menu: the lines have 240, 213 or 180 then, it has 200,
  182 or 160, and the place what is between. `preview_info` in the launcher's settings remembers it. Its rows are `Info::rows`, a list of what each is and
  what it is for this file, so another row is no other layout. The kind is what Windows calls files of that name; nothing of it opens the
  file. While no file is selected the place has its room as well.
- **A wait first.** The plug-in is given a file once it was selected for 150 ms. What was seen before stays until the plug-in names the
  new file, for 500 ms at most from the change; then the place says 正在读取 with the new name.
- **One number a file.** Of what the plug-in says only the file that is wanted now counts.
- **The window is not trusted.** It is shown only when it belongs to a process in the plug-in's job.
- **It never has the keyboard.** The window is never active. What it does with the pointer is its own.
- **When it is over** (`PreviewOver`) the plug-in stops what plays and lets go of the file. A plug-in that is not kept in the background is
  started for the first file and told to end half a minute after the last one, so that the next look at a file is soon there.
- **When it fails** the place says why, and the next file tries again. The same file is tried again only when it is asked for, after 1, 10
  and 60 seconds. Nothing seen in 10 seconds counts as no answer, though a late one still shows. A plug-in that has not come back from one
  message for that long, or for 1.8 seconds once the preview is over, is stopped, unless its panel, its settings or a window of its own is
  open. For one kept in the background a crash counts as any other, but the next file starts it even after the last of them.
