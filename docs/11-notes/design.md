# 11-notes: how the notes are built (2026-12-25)

`specs/11-notes.md` says what the user sees. This document says how it is made, and what was chosen where the
specification leaves the choice to the implementation or says nothing.

## 1. Stages

| Stage | What | State |
| --- | --- | --- |
| 1 | `ft-notes-core`: lines, editing and undo, folders, search, the file format, Markdown | done |
| 2 | Keeping the files: saving, pictures, 最近删除, failures | |
| 3 | The editor: layout by line, headings, lists, input methods | |
| 4 | Pictures: pasting, dropping, showing | |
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

There is no mark for a note that was deleted for good. No other computer knows of the note, so nobody has to be told.
Synchronising will need such marks, for notes that were sent.

## 5. Search

A name matches as names do in the input window, with readings and initials. The content matches text that stands
together in one line. For it, the full-width forms of all ASCII characters count as the ASCII ones, not only letters and
digits, and all the cases of a letter are one, `ß`, `ẞ` and `SS` too. `search::Index` holds the folded text of one version of a note. With 1,000 notes of about 2,000 characters a
search took less than 10 ms and making all the indexes about 0.2 s, in a release build on the development machine while
other programs were being built on it.

## 6. Markdown

Each line of the note is one line of the file; an empty line is added only where Markdown would otherwise join a picture
or a list with the text after it. A line of body text that another one follows ends with two spaces, which keeps the
break. What Markdown would read as formatting, HTML included, gets a `\` before it, and `a_b`, `3 * 4` and `C:\folder`
stay as they are. White space at the beginning and the end of a line is not exported.
