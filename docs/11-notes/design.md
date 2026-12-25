# 11-notes: how the notes are built (2026-12-25)

`specs/11-notes.md` says what the user sees. This document says how it is made, and what was chosen where the
specification leaves the choice to the implementation or says nothing.

## 1. Stages

| Stage | What | State |
| --- | --- | --- |
| 1 | `ft-notes-core`: lines, editing and undo, folders, search, the file format, Markdown | done |
| 2 | `ft-notes-win` and `notes`, `saves` in the core: saving, the pictures' copies, 最近删除, failures | done |
| 3 | `ft_ui::note_editor`: layout by line, headings, lists, selecting, input methods | done |
| 4 | Pictures: pasting, dropping, showing, the large view | done |
| 5 | The window, the actions and results in the input window, the settings | |

Nothing of it can be seen in the program before stage 5. Synchronising with an account is not in the specification.
The ids of the lines are kept from the first version on because it would need them: without ids, two computers would
give one line two different ones later.

## 2. The note

A note is a list of lines. A line is words with a style and a tick, or one picture. Each has an id of 16 random bytes.

| Edit | Ids |
| --- | --- |
| Typing, ticking, another style, moving a line | stay |
| Enter in a line | what is before the caret keeps the id, what is after it gets a new one |
| Enter at the beginning of a line | the words keep the id, the new empty line is above them |
| Joining two lines | the upper line's id stays, or the lower one's when the upper line is empty |
| Pasting | every added line has a new id |
| Undo and redo | the ids come back with the lines |

- **Undo** keeps, for each step, only the text or the lines that changed. So the steps need no limit while the window
  is open (REQ-1113). A run of typing, of Backspace or of Delete is one step, as in the text field of the other windows.
- **An input method's** unfinished text is not in the note. The window draws it over the note and hands over what was
  committed.
- **The limit** of 1 MB counts UTF-8 bytes and one for each line break, as the clipboard history counts a text. An edit
  that would go past it is turned back whole. A note that is longer already can still be made shorter.
- No type that holds what the user wrote prints it with `Debug`, so it cannot get into a log line (SAFE-1105).

## 3. What the specification leaves open

| Case | What happens |
| --- | --- |
| Enter in the middle of a list line or a heading | the new line is of the same kind, not ticked |
| Enter at the end of a heading | body text |
| Backspace at the beginning of a heading or a list line | body text first; the next press joins the lines |
| Backspace or Delete towards a picture | the picture is selected, and the next press deletes it. Right beside it, it is deleted at once. An empty line between goes first |
| `- ` typed in a line that is an item already | stays as typed; the same for the other two |
| Choosing a style that all selected lines have | body text |
| Text from another program pasted in a list | the added lines go on with the list, not ticked. `- ` in it stays text |
| Plain text of a copied part | a picture is left out. A part of one line has no list mark |
| A selection that ends at the very beginning of a line | that line is not switched, ticked or moved |
| A new note where only Enter was pressed or a style was chosen | holds nothing, so it is not kept (REQ-1106) |
| A note whose words were all deleted again | is kept; the core reports that it has no name |
| Order of search results | the order of the list (REQ-1128) |

## 4. The files

One JSON file for each note and one for the folders, each with the number of its format, now 1. Reading is strict: a
field, a style or an order of things this version does not write makes the file unreadable, and it is then left as it is
and reported (SAFE-1102, SAFE-1103). Repairing it would write back only what was understood. So **each change to the
format, a new field included, needs a new number**, and the test `the_format_of_version_1` must keep passing.

A note keeps the id of its folder. When that folder does not exist, the note is shown in 未分类. So losing the folders'
file loses no note.

A picture is kept as the SHA-256 of its file with its format and its size in pixels. The size lets the window leave the
right space for it before it is read, and when it is missing. `Editor::pictures` names every picture that the note, its
undo steps and its redo steps use: the others may be deleted (REQ-1123).

```text
<data folder>\notes\folders.json
<data folder>\notes\<id of the note>.json
<data folder>\notes\pictures\<SHA-256 of the file>.<png, jpg, webp, gif or bmp>
```

There is no mark for a note that was deleted for good. No other computer knows of the note, so nobody has to be told.
Synchronising will need such marks, for notes that were sent.

### Who does what

`notes::Notes` lives on the window's thread. It holds all the notes, makes every change, and knows what has to be
written. It gives that out as jobs. `keeper::Keeper` is one thread that does the jobs one after the other and answers.
So the window never waits for the disk, and what could not be written is still in the window (REQ-1136).
Notes can be made before the files are read. Folders cannot, because their file would be written over.

| What changed | When it is written |
| --- | --- |
| Typing and every other edit | 0.7 seconds after the last one, 4 seconds after the first one at the latest |
| Leaving the note, closing the window, ending the program, pinning, moving, deleting, folders | at once |
| Something that failed | 5 seconds later, again and again; at once when the note is left or the program ends |

- **Writing** makes `<name>.tmp`, brings it to the disk and renames it over the old file. A program ended at any moment
  leaves the old file or the new one. Half a `.tmp` is removed at the next start.
- **Another program that reads the file** at that moment, such as a virus scanner, makes the usual rename fail. In a
  test with a reader that never stopped, half of them did. A second kind of rename and a few tries follow, and none did.
- **Deleting a folder** writes its notes first, and the folders once all of them are on the disk. Ended between the two, the program has the notes in
  最近删除 and the folder still there.

### Files that cannot be read

| File | What happens |
| --- | --- |
| A note that is damaged, of a newer version, or that Windows does not let us read | stays, is never written or deleted, and is reported with its path |
| The folders, damaged | reported; the file is renamed to `folders.json.unreadable-<seconds>` when folders are next written |
| The folders, of a newer version or not readable | stay; no folder can be made or changed until the next start |
| A file with any other name | not touched, not reported |

### When a picture's copy is deleted

A copy goes when no note, no note in 最近删除 and no undo step uses it. That is looked at after the start, after a note
was deleted for good, after the window closed and after a picture came in. It waits until every file is written: until
then a file on the disk may still name the picture. It also waits while a picture is on its way into a note.

What was copied last inside the program keeps its pictures too (`Notes::copied`), so it can be pasted after it was deleted
in its note. Deleting the last note that has a picture for good is stronger (REQ-1134): then the picture goes, and pasting
leaves it out and says so.

A note that cannot be read may use any picture. While there is one, only the pictures of notes that the user deleted for
good go (REQ-1134), and not those whose SHA-256 stands in that note's file (SAFE-1102). So **every later format has to
write the SHA-256 of its pictures in full**, as 64 hexadecimal digits in a JSON string. When the file cannot be looked at
for a moment, the deletion is tried again.

### How a picture comes in

`Keeper::take_in` gives files or what was on the clipboard to a second thread, `intake`. It reads and checks each one, has the
keeper write the copy, and answers once for the whole request: the good ones, and the others with the reason. Only then do they go
into the note, as one undo step. So the note never names a picture that has no copy, and neither the window nor the saving
waits for a large one.

`picture::check` decodes the whole file before it is accepted. The size it reports is the one the picture is shown with: a
photo taken on its side has its sides exchanged.

| Case | What happens |
| --- | --- |
| A file | its bytes are kept as they are. What it is called says nothing |
| A PNG, JPEG or GIF on the clipboard | the same. It is no file, so only its pixels are limited (REQ-1121) |
| A bitmap on the clipboard, also our own screenshots | is read as the clipboard history reads it, and kept as a PNG |
| A picture copied in the notes, while others are on their way | waits for its turn, so that they stand in the order they were asked for |
| A new, blank note is left while pictures are on their way | it stays until they are there, and goes when none was good |
| A folder, or a drawing in SVG | refused as not supported |
| A file on another computer: a network path, a drive letter that stands for one, or a link that leads there | refused with a reason of its own before anything touches it, as reading it would use the network (SAFE-1104). The others of the same request go in |
| The program ends while pictures are read | they are left out: no note has them. Neither saving nor the end waits for them, as a slow disk can take long |

### For the next stages

- **The window** (5) calls `Notes::jobs` when `Notes::next_job` says so, and `Notes::expire` when the day changes. It
  installs no update while it is open or `Notes::all_saved` is false (SAFE-1107).

## 5. The editor

`ft_ui::note_editor` draws one note and turns keys, the pointer, the clipboard and input methods into calls of the core's
`Editor`. It keeps no copy of the note: `NoteHost` lends it the `Editor`. What the user does goes to the holder as
`Changed` or `TooLong`.

| Keys | What |
| --- | --- |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+3`, `Ctrl+0` | 标题, 项目, 待办, 正文; the first three once more: 正文 (REQ-1109) |
| `Ctrl+Enter` | ticks the selected to-dos, or unticks them when all are ticked (REQ-1111) |
| `Alt+↑`, `Alt+↓` | move the selected lines (REQ-1112) |
| `Ctrl+Z`; `Ctrl+Y`, `Ctrl+Shift+Z` | undo; redo |
| `Ctrl+←`, `Ctrl+→`, `Ctrl+Backspace`, `Ctrl+Delete` | by words |

The rest is as in the text fields of the other windows. `Tab` and `Esc` are left to the window.

| Case | What happens |
| --- | --- |
| A word in Chinese or Japanese | the run up to the next mark, blank or Latin letter, for a double click too: there are no blanks to go by |
| A character | what is seen as one: a family emoji goes with one Backspace |
| A press below the note | the end of the note |
| A press in the space before a to-do's words | ticks it, on the first row; the caret stays |
| A drag past the upper or lower edge | scrolls, faster the further away the pointer is |
| Text from another program | control characters are dropped, and every kind of line end ends a line |
| Pasting what this program copied | styles and pictures stay. The clipboard carries a mark beside the plain text, so the same text copied by another program is plain |
| A note in 最近删除 | can be selected and copied. It takes no text, so no input method opens |
| A tab | is kept, and drawn as a blank of one width |
| Two pictures one after the other | have a small space between them |
| Files, text and a picture on the clipboard at once | files first, then text that is not blank, then the picture, as in the clipboard history (REQ-216 to REQ-218) |
| Files that are dropped | the caret goes to where they are let go, and they go after its line, which a line shows meanwhile. While an input method composes, the caret stays where it is, and they go after its line there |
| Pictures that come in after the user went on | go after the line they were meant for, wherever it is now, or where it was when it is gone. The caret, what is selected and what is in sight stay. Without anything done since, not even scrolling, the caret goes to after them |
| Two are asked for at one place before the first has come | they stand in the order they were asked for, with the caret after the last one |
| Pictures that come in while lines are selected | after the last one, so that typing does not take them away |
| A press beside a picture | the caret goes there. A press on it selects it, and does not scroll |
| A picture copied alone | goes on the clipboard as a picture. Pasted in the program it is the same file again |

**Layout.** Each line keeps where its rows begin and end, and only a line that changed is wrapped again. Rows are cut by the
widths of single characters, which GPUI remembers; a row is shaped only when it is in sight or asked for. With the
system's fonts and a window 700 units wide, a key press cost at most 5.3 ms up to what is handed to the graphics card, in
notes of 100 KB of many lines, of 11,000 short ones and of a single line. In one line of 1 MB it was 29 ms (PERF-1102 allows
50 ms; release build, development machine, while other programs were at work). `typing_in_a_long_note` measures it.

**Input methods.** What is being composed is drawn at the caret, underlined, in the place of the selection. The selection
stays in the note until the text is committed, so giving up brings it back, and the two are one undo step. The input
method is told the text of the caret's line only, and its window goes where the caret will be after scrolling.
While it composes, the note takes no keys, and a press only ticks boxes. `change`, `cut` and pasting do nothing either:
GPUI cannot make the input method end, and text put in for it would come a second time. So the tool bar is off while
`composing`. An input method may also name a part of the line that is partly or not at all in its text (Windows never
does): the note is not changed for it before all of it is committed, in one edit. What it composes goes on in another
note that is shown, at its caret and in the place of nothing that is selected there, but not in one that cannot be
edited.

**Pictures.** `album::Album` has the pictures that are in sight read and made to size on another thread, one at a time, and the
note is drawn again when one is there. Each is made exactly as large as it is drawn, in pixels of the screen, so it is
sharp at every scaling (REQ-1119). When the width changes, the old one is drawn until the new one is ready. It is cut into tiles of 2,048
pixels, because a long screenshot is higher than a texture can be. Up to 96 MB are kept, and what was seen longest ago goes
first. All of it goes with the window. A picture whose copy is missing or damaged, or is not as large as the note
says, has a frame with a short text; it is looked for again when the note is shown again or a picture comes in (REQ-1122).
Whenever a note is shown, the copies of its pictures in sight are read once more; until then the ones already made are drawn.

**The large view** (`picture_view::PictureView`) shows all of a picture, and after a press, `Space` or `Enter` one pixel for one
of the screen, with the pressed point staying under the pointer. Then the wheel and the arrow keys move it. `Esc` closes it.

### For the next stages

- **Pictures** (5). For `NoteHost::take_in` the window calls `Notes::picture_arriving` and `Keeper::take_in`, and remembers the note
  and the place. For `Told::Taken` it calls `NoteEditor::insert_pictures`, or `Notes::insert_pictures` when another note is shown or it is in 最近删除 by now, also when all were refused and always in the order the answers come, then
  `Notes::picture_arrived`, and tells the user which were refused. `NoteHost::pictures` is `files::picture_pixels`. The
  button and its dialog call `NoteEditor::add_pictures`; 另存为 is `files::save_picture_as` for
  `NoteEditor::selected_picture`. `NoteHost::copied` and `can_paste` are `Notes::copied` and `Notes::can_paste`.
  `NoteHost::copy_picture` has to put a standard bitmap on the clipboard, which GPUI does not do, and to remember
  the clipboard's sequence number for `picture_is_copied`. To be tried there: K-1104, K-1105, and PERF-1104 after pictures were shown.
- **The window** (5) implements `NoteHost`. For a note in 最近删除 it lends an `Editor` of its own and says it is not
  `editable`, because `Notes::open` gives none. It calls `NoteEditor::show_another` for another note, and
  `NoteEditor::change` for the tool bar. A real input method and two screens of different scaling (K-1112) are to be tried there.

## 6. Search

A name matches as names do in the input window, with readings and initials. The content matches text that stands
together in one line. For it, the full-width forms of all ASCII characters count as the ASCII ones, not only letters and
digits, and all the cases of a letter are one, `ß`, `ẞ` and `SS` too. `search::Index` holds the folded text of one version of a note. With 1,000 notes of about 2,000 characters a
search took less than 10 ms and making all the indexes about 0.2 s, in a release build on the development machine while
other programs were being built on it.

## 7. Markdown

Each line of the note is one line of the file; an empty line is added only where Markdown would otherwise join a picture
or a list with the text after it. A line of body text that another one follows ends with two spaces, which keeps the
break. What Markdown would read as formatting, HTML included, gets a `\` before it, and `a_b`, `3 * 4` and `C:\folder`
stay as they are. White space at the beginning and the end of a line is not exported.
