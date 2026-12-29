# 14-files: finding files by name (2026-12-30)

`specs/14-files.md` is built in three pull requests:

1. `ft-files-core`, this one: everything that needs no operating system. Nothing uses it yet.
2. The process that reads the drives, follows their changes and answers searches (`ft-files.exe`).
3. The input window, the settings, the installer and the notice after an update.

## 1. Where things are

| Module of `ft-files-core` | What |
| --- | --- |
| `rules` | The range, the added and excluded folders, the secondary places: whether a folder is searched, and its zone (personal, usual, secondary) |
| `name` | How one name is kept: any Windows name, back exactly as it was |
| `query`, `reading` | What was typed, whether a name answers it and how well, which characters to mark |
| `scan` | Finding places in a block of names |
| `pack` | The packer |
| `block` | Blocks, their filters, the free space of the store, the work on one block |
| `index` | The folder table, taking in what a folder has, another range or tier |
| `search` | One search on several threads |
| `save` | The index in a file |
| `tier` | What each tier may use, the recommended one |

## 2. Names without a record for each

The owner's computer has 16 million names. A record for each would cost more than the names. So a file is only its
name, in a block of 256 KB, and only folders have a record (32 bytes).

- The names of one folder stand together as a *run*, after a header with the folder's number and a count.
- A hit finds its folder by going back to the header.
- When a folder changes, all of it is read again and written as a new run with the next count. The old run is dead: its
  count is no longer the folder's. A block more than half dead is written again without them.
- A folder that is moved or renamed keeps its record, so what is in it is not read again, unless a rule is about a path
  that goes through it (section 4).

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

## 7. Measuring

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

- The packed sizes are too good here, because `C:\Users` has a great many copies of the same packages. The appendix of
  the specification has the sizes of the whole drive, measured with the prototype.
- The drive's reads came from the Windows cache.
- Two million Chinese names, the search by readings: 60 to 170 ms in all tiers, without memory of its own.
- Taking in 2,000 changed folders: 4 ms. Looking for the folders that went, among a million: less than 60 ms. Packing
  the blocks they were in: 15 ms.
- The table for 7 million names: 37 MB, made in 0.17 s, read in 0.11 s.
