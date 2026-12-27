# 11-notes: synchronising with the account (2026-12-27)

`specs/11-notes.md`, section 2.7, says what the user sees. This document says how it is made. How a note is made and kept is in
[design.md](design.md).

## 1. Stages

| Stage | What | State |
| --- | --- | --- |
| 6a | `ft_notes_core::merge`: two changed versions of a note or of the folders become one. `ft_notes_win::vault`: the recovery code, sealing and opening | done |
| 6b | What to send and to fetch and when, kept on the disk, tried against a site in the test that fails, repeats and answers late | |
| 6c | The site: its interface and tables, in the repository of the site. It shows no notes | |
| 6d | The program: the requests, the account's page, the state in the notes' window, choosing between two versions, undo | |

The site must have a backup of its database that was restored once in a test, before 6d is released.

## 2. Merging

It is done on the computer, never by the site, which cannot read anything. The site only takes a new version of a piece when it
was made from the version the site has. Otherwise the computer fetches that one, merges and sends again.

Three versions go in: `base`, the last one that both had; `local`; and `site`. What one side changed is taken over. What both
changed in different ways is the site's, but words are never dropped for it.

| Case | What happens |
| --- | --- |
| Words, kind and tick of a line | each looked at alone (REQ-1154) |
| Both gave a line other words | the site's words stay in the line, this computer's go under it in a new line. Both carry one id in `rival` (REQ-1155) |
| One of the two has no words left | the words stay, and there is nothing to choose between |
| A line of the two is deleted, or the mark is taken away | that is the choice. A mark on one line alone means nothing. A choice does not count for a text that came after it: that one stays marked. When the line that was dropped was changed on the other side, it stays and is marked again together with what was chosen |
| Other choices on two computers | all the lines that one of them kept, marked again, also when one of these has a new rival by now |
| Of three or more, each side deleted another one and has not chosen yet | those are gone, as long as one is left that both have |
| Two of a group have the same text | one of them stays: the one that was chosen, or else the site's. Two that were both kept on purpose stay |
| A line that was deleted on one side | goes when the other left it as it was. Moving it does not count as a change |
| The order | first of the lines that both have: two of them stand as on the side that turned them. When that cannot be, or one line was moved to two places, the site's order stays. Then what only one side has goes after the line that is before it there; the site's new lines come first at one place, and so does a line that was deleted here, changed there, and before it in `base`. What was added between two lines stays between them, unless the other side turned these, and what one side added at several places keeps its order when that can be. Lines that go do not count when it is asked what was moved |
| Each side deleted what the other had left | one empty line |
| No `base` | nothing is known to be deleted, so all lines of both stay. Lines with one id are one |
| 最近删除 | a note whose lines were changed on the other side does not go there. One that went with its folder (`with_folder`) does not either when the other side had moved it (REQ-1157). To another id of the same folder (`also`) is no move |
| Deleted for good | `outlives` says whether the other version stays |
| Folders of one name | one folder: the site's. It keeps the ids of the others in `also`, because a computer that was away may still write notes with them |
| The name of a folder that one side renamed and the other made a part of another one | the new name. To become a part of a folder with another name is a new name too, also when that folder is deleted by now. When both gave it one: the site's |
| A folder that was joined on one side and deleted on the other | each id is looked at alone. Those that were not deleted stay one folder |

`merge` gives the same result for the same three versions, but for the ids of new lines. So the result is kept on the disk
together with the version it was made from, before it is sent.

## 3. The files

`rival`, `with_folder` and `also` make a file version 2. A file without any of them is still written as version 1, which older programs
read. A version 2 file without any of them is not taken, as the program never writes one.

## 4. Sealing

Everything is sealed on the computer (SAFE-1108). Windows does the cryptography, so no package was added.

**The secret** is 16 random bytes. The program keeps it encrypted for the Windows user. The recovery code is the secret and 12 bits to
notice a wrong letter with: the first 12 bits of SHA-256 of `FinalTools notes recovery code 1` and the secret. These 140 bits are
28 letters of 5 bits from `0123456789ABCDEFGHJKMNPQRSTVWXYZ`, the highest first, in groups of four. When it is typed, case,
blanks, hyphens and full-width forms do not matter, `O` is `0`, and `I` and `L` are `1`. The secret is random and long, so no slow
hashing is needed to protect it.

| Key | HMAC-SHA-256 with the secret as the key, of |
| --- | --- |
| for the content | `FinalTools notes 1 content` |
| for the names of pictures | `FinalTools notes 1 picture names` |

**A sealed piece** is the byte 1, a random nonce of 12 bytes, the encrypted bytes, and the tag of 16 bytes: AES-256-GCM with the key for
the content. What the piece is goes in as the additional data, so that the site cannot give out one piece as another (SAFE-1109):

| Piece | Additional data | Content |
| --- | --- | --- |
| A note | `note`, a zero byte, the 16 bytes of its id | its file |
| The folders | `folders`, a zero byte | their file |
| A picture | `picture`, a zero byte, the 32 bytes of its name | its file |
| The proof | `proof`, a zero byte | nothing. A code is the account's when it opens this |

A picture's name on the site is HMAC-SHA-256 of its SHA-256 with the key for names. The SHA-256 itself would tell the site which
known picture it is.

What this does not hide: how many pieces there are, how large each is, and when it changed. And the site could give out an older
version of a piece, or say that there is none. What is done about that belongs to 6b.
