# 08-plugins: the store, installing, and the 插件 pages (plug-ins PR 3, 2026-12-19)

The owner's ruling of 2026-12-18 (recorded outside the repository): the store is a public GitHub repository,
`finalseries/FinalTools-plugins`, whose index the owner signs with the release key; listing a plug-in is a pull
request to that repository, which the owner reviews and merges. This document covers the third pull request: the
index and the package formats (fixed with the plug-in repository's tooling, PR 4), fetching and verifying them
through the update module's adapters, installing into the data folder, `plugins.json`, and the management centre's
插件 function with its two pages. The model (`design.md`), the process (`native.md`) and the panel (`panel.md`) are other
documents' matter. The store's new look and its large cards for what is new were planned in `news.md` (2027-01-01),
which has the format of what is new and how each part looks; sections 2, 5 and 6 here say how they work.

## 1. Shape

| Layer | Crate | What |
| --- | --- | --- |
| Pure logic | `ft-plugin-store` | `index` (the signed list), `zip` (the archive, read with limits), `package` (the archive against `plugin.json` and the index entry), `install` (staged, whole or not at all, over an `Fs` trait), `record` (`plugins.json`), `catalog` (what the store page lists), `page` (what a plug-in's own page shows), `news` (what is new, and the collections), `front` (which of it the store opens with), `auto` (when plug-ins are updated unasked, and which), `text` |
| Network and crypto | `ft-update-win` | `http::get_guarded` (WinHTTP, added for the store: redirects checked hop by hop), `crypto::sha256` and `crypto::verify_p256` (CNG); `http::get` and `get_to_file`, the update's, are unchanged |
| Service | `ft-launcher-win/src/app/plugins.rs` | The state, the short-lived threads (the index, a package, the pictures), `WM_PLUGINS`, the pages' hooks, the 常规 switches' hooks; `plugins/auto.rs` runs `auto`'s steps, `plugins/handed.rs` what comes from the person's own files (section 9) |
| Screens | `ft-launcher-win/src/centre/plugins.rs` | 商店, a plug-in's page and 我的扩展 as items of the centre window, drawn by `ft-ui` (`centre/shop.rs`) |

`ft-plugin-store` depends on `ft-plugin-core`, `ft-update-core` (the hex, base64 and the key), `serde`,
`serde_json` and `miniz_oxide 0.8` (the inflate of a package's entries, with a size limit; the same version GPUI's
own tree already carries, approved by the coordinator on 2026-12-19 as the `image` and `unicode-segmentation` cases
were). `#![forbid(unsafe_code)]`; no network, no window; `std::fs` only behind the `Fs` trait.

## 2. The index

`index.json` and `index.json.sig`, two assets of the plug-in repository's release tagged `store-index`
(`https://github.com/finalseries/FinalTools-plugins/releases/download/store-index/…`), replaced whenever the index
changes. Not under `releases/latest`: every plug-in has a release of its own, so `latest` moves with each of them.

`index.json` is UTF-8, at most 1 MiB, at most 500 plug-ins: `{ "v": 1, "generated": <Unix seconds>, "plugins": [ … ] }`.
Each plug-in: `{ "id", "name", "version": "MAJOR.MINOR.PATCH", "author", "description"?, "api", "keywords": [1..8],
"panel"?, "background"?, "icon"?, "en"?, "page"?, "package": { "url", "size", "sha256" } }`.
The id, name, version, author, description, keywords and `en` follow `plugin.json`'s rules exactly:
`index::decode` runs `ft_plugin_core::manifest::check` over them (with a stand-in entry name), so there is one rule
set. The id is unique in the index. `api` is the plug-in's host API, per entry, so an older FinalTools can tell which
entries it may install once the API moves: an entry for a later API is listed with 需要更新 FinalTools 才能安装此插件
and one for an earlier API with 插件尚未更新，暂时无法安装, neither with a live button. An entry for API 1 may list
`permissions`, which are not looked at; one for this build's API that lists any is refused. Unknown fields are ignored.

`package.url` must be a release asset of the plug-in repository: `<releases>/download/<tag>/<file>`, exactly two
segments of 1 to 128 bytes of ASCII letters, digits, `.`, `_`, `-`, neither starting with `.`, no query, no fragment
(`index::is_asset`; the recommended tag is `<id>-v<version>` and file `<id>-<version>.zip`). Both addresses are read
with `ft_plugin_core::url::parse`, the parser every request goes out with, and the scheme, host and port as written
must be the repository's. `size` is 1 to 64 MiB
and `sha256` the zip's SHA-256 as exactly 64 lower-case hexadecimal digits (upper case, another length or anything
around them is refused). `icon` is optional and follows the same rule with a `.png` name; it is checked and not used, since the
page names the icon with its size and hash.

`page` is what the store shows besides the manifest (`page::Page`, 2026-12-24): `{ "summary", "features"?, "changes"?, "released"?, "needs"?,
"network"?, "running"?, "cost"?, "note"?, "icon"?, "shots"? }`. `summary` is one line of at most 40 characters; a list has at most 8
lines, each line at most 100; `released` is `YYYY-MM-DD`. `icon` is `{ "url", "size", "sha256" }` and each of up to 5 `shots` the
same with a `title` of at most 24 characters: a `.png` by the asset rule, an icon at most 1 MiB, a screenshot at most 2 MiB. The
page is only read: it decides nothing about what is installed or run. So one that breaks a rule is left out, and its plug-in is listed without it.
`en` (2027-01-01) has the page in English for an interface that is not in Chinese: `{ "summary", "features"?, "changes"?, "needs"?, "network"?,
"running"?, "cost"?, "note"?, "shots"? }`, with up to 80 characters for the summary, 200 for a line and 48 for the title of a screenshot, since
English takes about twice the letters on the same room. Without `shots` of its own it shows the page's; one without `en` is shown as it is.
FinalTools 0.8.1 and earlier ignore the field. The plug-in repository's `ft-store` writes pages with a copy of this very file and of `news.rs`.

What is new (2027-01-01, `news.md` section 1 has each field and its limits): a page may also have `news` (`news::News`: what is new in the
plug-in, with a picture and, for a feature, what it changed and how to use it), `category` (`files`, `ask`, `media` or `system`) and `online`
(whether it connects to anything). The index itself may have `news`, a list of up to 5 features of FinalTools, and `collections`, up to 4 lists
of 2 to 8 plug-ins that go together. Each of these that is off its shape is left out by itself and costs neither its page nor the index
anything; an `en` that is off leaves only the English out. FinalTools 0.21.0 and earlier ignore them all. `front::news` is all there is to
show: of the last 30 days, the newest first, without the plug-ins this build cannot install. The first 10 are the large cards.

`index.json.sig` is one base64 line (standard alphabet, padded, at most 1 KiB, one line feed after it allowed and no
other white space anywhere, a carriage return or a second line feed among it): the 64-byte `r‖s` ECDSA P-256
signature over the SHA-256 of `index.json`'s bytes as served, byte for byte, with the key of
`ft_update_core::key::PUBLIC_KEY`. The app fetches both, hashes the index's bytes with `crypto::sha256`, checks the
signature with `crypto::verify_p256`, and only then reads the shape. A test build takes its key and its loopback
server from `store-test.txt` in the data folder (`url\t…`, `key\t…`, and `auto` for the updates nobody asks for, section 5), as the update takes `update-test.txt`; a normal
build never reads it.

Every request of the store goes through `http::get_guarded`: WinHTTP's own following of redirects is turned off on
it (`WINHTTP_OPTION_REDIRECT_POLICY_NEVER`, so a 3xx comes back as it is), and each address a redirect names is
checked before it is requested (`index::may_redirect_to`): an address `ft_plugin_core::manifest::plugin_url` takes
(`https`, no user name or port, a lower-case host) whose host is exactly `github.com`, `objects.githubusercontent.com`
or `release-assets.githubusercontent.com`; anything else ends the request. A `Location` is resolved on the parser's
reading of the address it came from, and the result must parse too. At most `index::MAX_REDIRECTS` (5) hops. A test
build also follows its loopback server's own origin (the same scheme, host and port as the parser reads them).

## 3. The package

A zip, read whole from memory after its size and SHA-256 matched the index (`zip::read`, then `package::read_for`).
Entries are plain file names at the root: 1 to 128 bytes of ASCII letters, digits, `.`, `_`, `-`, not starting or
ending with `.`; nothing with `/` or `\`, no folder entries, no names that differ only in letter case, and no name
Windows keeps for a device (`ft_plugin_core::manifest::is_device_name`, the rule a plug-in's id and files are held
to: CON, PRN, AUX, NUL, COM0 to COM9, LPT0 to LPT9, in any case, with any extension after them: `nul.txt` and
`Com1.tar.gz` are refused). `install::install` checks the id and every file name once more before it writes
anything (`Failure::Name`). Methods are stored (0) and
deflate (8); encryption, zip64 (the record's or an entry's `0xFFFFFFFF` markers, the `0x0001` extra field, a second
disk, counts that disagree, a zip64 end-of-central-directory record or locator even when the classic record's fields
fit), every other method and a directory that does not line up with its headers are refused.
Each local header must say what its directory entry says: the same name (byte for byte), method and flags, and,
unless the flags announce a data descriptor (bit 3), the same CRC-32 and sizes; with a descriptor the local CRC-32
and sizes may be zeros, and the directory's are used. Sizes and the CRC-32 come from the central directory (a data
descriptor may be present and is not read);
inflating stops at the announced size and the result must be exactly that long; the CRC-32 must match. Limits: 32
entries, 64 MiB per entry, 96 MiB together, and a deflated entry over 100 times its compressed size is a bomb.

Inside: `plugin.json` (checked as the host checks it), the `.exe` it names (`package::is_program`: `MZ`, then the header
of a 64-bit program for the Windows desktop or console, not a DLL and not a driver, so a mistake in packing is told at install), the `.png` it names if any,
and anything else at the root (a DLL, a licence, a readme). The manifest must say what the index entry said,
field by field: id, version, api, name, author, description, keywords, `panel`, `background` and `en` (`package::matches`). The
store page showed the entry before 安装 was pressed, so a package that says otherwise (that it runs all the time, say) is
refused with the field named, however good its hash.

## 4. Installing, updating, removing

Every step is renames inside `plugins/`, so each one is all or nothing, and the staging folder
`plugins/.staging/` says by its names what an unfinished step left: `<id>-<nonce>.new` (files written, not yet
the plug-in), `<id>-<nonce>.old` (a backup: the plug-in as it was before an update), `<id>-<nonce>.done` (a backup
retired once the step it guarded is committed) and `<id>-<nonce>.gone` (a committed removal). The rules over them:

- (a) The committed version of a plug-in is whole in `plugins/<id>`, or, while nothing is under that name, in its
  latest backup; the next start puts that backup back. There is always one of the two, unless a removal committed.
- (b) A committed removal leaves neither: the plug-in is renamed to `.gone`, and any other backup was retired first.
- (c) A committed update is never undone: `plugins/<id>` is the new version, and every backup is retired (renamed
  to `.done`) before the start could take one for the plug-in.
- (d) A backup is never deleted. Only `.new`, `.done` and `.gone` are; a rename the start cannot make (a file held)
  leaves the backup where it is for the next start.
- (e) The settings follow the disk (below): `plugins.json` holds an entry for a plug-in exactly when it is there,
  naming its installation's mark, with the settings it had while it is the same installation; `plugins/disabled.txt`
  lists it exactly when it is there as the installation the person turned off.

A question the disk cannot answer is unknown, never "not there": whether a folder is there (`Fs::exists` is
`Path::try_exists`), what a folder holds (a listing, or an entry's type, that fails is an error for the whole
listing), a mark, `plugins.json`, `disabled.txt` (a read is "not there" only when the system says the file is not
found). Each file is read at most one byte past its limit (`Fs::read` takes the limit), never whole: `plugin.json`
64 KiB (`manifest::MAX_MANIFEST`; longer, the folder does not load), a mark 40 bytes (longer, no mark),
`disabled.txt` 64 KiB (`install::MAX_DISABLED`, as long as a manifest) and `plugins.json` 1 MiB (`record::MAX_FILE`,
as long as the index); a longer `disabled.txt` or `plugins.json` is one that cannot be read. So neither is written
longer than its limit: a write that would pass it is refused before anything is written (it could not be read
back), the file stays as it was, and the page says the change was not saved (设置未保存。, 扩展设置未能写入文件。). A
step that needs the
answer stops before it changes anything and says why (`Failure::Unknown`): an install,
an update or a removal (each asks the disk everything it needs first: the staging listing, whether `plugins/<id>` is
there, the mark of the plug-in as it stands), taking a leftover id off `disabled.txt` for a new installation (only
when the disk said there is neither a folder nor a backup of the id). A start leaves the part that needs the answer
for the next start: an unknown staging folder or folder stops the cleaning, and everything after it; an unknown
plug-ins folder or mark leaves `plugins.json` and `disabled.txt` alone; an unknown `disabled.txt` is left alone. The
pages go on as they are: a plug-ins folder that cannot be listed keeps the list the page showed; a `disabled.txt`
that cannot be read keeps the one last read, or, with none read yet, shows each plug-in 状态未知 (never on) with the
line 无法读取停用列表…, and 停用/启用 is not offered (what 停用 or 启用 just wrote is shown, even when the first read
after it fails); a `plugins.json` that cannot be read, or that is there and cannot be understood (bytes that are not UTF-8, decoded
strictly; not JSON; not a record; a format this build does not know), leaves the settings unknown: the file is kept byte for byte, the start makes no
settings, the store does not connect this run, no save writes over it, and the page says 无法读取扩展设置文件….

`install::install` over an `Fs` (the real disk is `StdFs`, whose folder renames wait up to two seconds for a file in the
folder that somebody has open: the virus scanner reads a program just written; the tests drive a disk in memory that
refuses, or cuts the run at, one chosen operation): the `.new` folder is made and the files written, with the mark `.install`; an
installed folder (an update) has its older backups retired and is renamed to `.old`; `.new` is renamed to
`plugins/<id>` (the commit); then the backups are retired and the `.done` folders removed. The mark is the plug-in's
as it stands (its folder, or the backup that is the plug-in after `Lost`), or the install's own number for a new
installation; a mark that cannot be read refuses the update (`Failure::Unknown`) rather than make it another
installation. A failure before the
commit undoes it: a write that fails removes the `.new` (what of it cannot be removed goes at the next start) and
leaves the installed version; a set-aside that fails does the same; a placing that fails renames the backup back (and says `Lost` if even that fails: the
backup is the plug-in then, and the next start puts it back).

`remove` takes the plug-in (`plugins/<id>`, or its latest backup while nothing is under the name) out: other
backups are retired, then the plug-in is renamed to `.gone` (the commit: a rename that fails, a file of the plug-in
held open, changes nothing, keeps the settings and is said on the page); after it its settings go, its id leaves
`disabled.txt`, and `.gone` is
removed, or left for the next start if part of it cannot be removed now. Nothing is ever deleted in place under the
plug-in's name. What the plug-in had saved (`plugin-data/<id>.bin`, `panel.md`, section 6) and its own folder (`plugin-data/<id>/`,
`native.md`, section 6) are deleted after the commit,
and by the next start if they could not be then.

`install::start` at start, with `plugins.json` as read (or none, when it could not be read): `clean_staging` first
asks the staging listing and, for each id with a backup, whether its folder is there, then puts the latest backup
back where nothing is under its name (a rename that fails keeps it, and the id's settings, for the next start),
retires the backups of an id that has a folder, and removes what is not a backup; then the plug-ins are listed with
their marks, the settings of a plug-in that is gone are forgotten (not for a backup still waiting), a folder whose
mark the record has no entry for (a first install whose write of `plugins.json` never happened), or only another
installation's, is given an entry of its own (the defaults, with the folder's mark), an entry that names no
installation is given the folder's mark (its keywords kept), and the ids that are gone leave `disabled.txt`. The app writes `plugins.json` when an entry was forgotten or made. `scan` lists every folder named
like an id with its manifest checked (the id must be the folder's, the program must be there). `plugins.json` is
read and written through the same `Fs` as the steps (`install::read_record`, `install::write_record`:
`plugins.json.tmp`, then renamed over it in one step).

A test drives every sequence of two steps from two starting states (nothing installed; 0.1.0 installed, turned off,
with settings of its own): install, update, remove, then nothing or another install, update or removal, then a
start, then a second start. Every file operation is numbered: the queries (whether a folder is there, a listing, a
read: the manifests, the marks, `disabled.txt`, `plugins.json` as the start reads it) as well as the changes (folders
made, files written, renames, the rename over `disabled.txt` or `plugins.json`, removals). In the steps and again in
the first start, it either refuses one operation (a query then has no answer), cuts the run there (what is on disk
stays, the process is gone, the next start runs), or refuses one and refuses or cuts a later one. After every
operation it checks (a) to (d) against what was committed; after a start with no fault it checks the disk, the
entry in `plugins.json` as it is on disk (there exactly when the plug-in is, naming the folder's mark, the keywords
of the same installation) and `disabled.txt` against (a) to (e). The starts depend only on what the steps left, so
each distinct disk is tried with every plan of faults of the first start once: 16 sequences, 6,278 plans of faults
in the steps leaving 343 distinct disks, 23,479 starts run on them, 343,510 cases in all, about 8 s in a debug build.
(Round 2 found that a mark read that failed made an update another installation. Round 3 makes every query that
fails unknown; each of the rules that follow from it, broken on purpose, fails a test.)

Known limit: the proof is for at most two faults in the steps and two in the first start, then a start with none. A
local disk that keeps failing beyond that (more faults in a row, or at every start) is not proved here; what the
rules above give then is that every step that cannot ask the disk changes nothing, and that every start leaves what
it could not settle for the next one.

`plugins.json` in the data folder (`record`, `{ "v": 1, "data": { "store_allowed": true, "auto_update": true, "plugins": { "<id>": {
"keywords": […]?, "install": "<mark>"?, "placed": "<mark> <place>"?, "allowed": "<mark> <place>"? } } } }`): the switch 允许连接扩展商店 and the switch 自动更新扩展 (both on by default) and each plug-in's
keywords the person chose over the manifest's (checked as the manifest checks them: 1 to 8, each 1 to 32
characters without white space, distinct; the field splits on white space only, so a comma is part of a keyword).
Keywords saved that are the manifest's own are stored as no choice at all, so they follow the manifest when an update
changes it. Removing a plug-in removes its entry. `placed` is the folder
the store itself made, by its mark and its place on the disk (`install::folder_name`): written by an install or an update alone, never from what a folder says of itself, so
that a folder copied from elsewhere with a mark in it is asked about, and so is a first install whose write of this file never
happened. `allowed` is a folder the store did not make that the person let run with 允许运行: its mark (`.install`, or this
program's own `.kept`, `panel.md`, section 6) and its place on the disk (`Fs::place`). Another folder in its place, a copy with
the same mark too, is asked about again. Each entry names the installation it belongs to: the mark is the
first install's number, written into the plug-in's folder as `.install` and carried over by every update. An install
over settings that name another installation (a removal whose write of `plugins.json` never happened) starts from
the defaults, and so does a start that finds the folder's mark is not the settings' own: a plug-in installed again
never takes the settings of the one removed. A start that finds a folder with a mark and no entry for it makes one
(the defaults, with that mark). Keywords the person saves are bound to the installation on disk
(`install::set_keywords`: the mark of the plug-in as it stands): while staging, the folder or the mark cannot be
read nothing is set and the page says 暂时无法读取插件文件夹，关键字未保存，请稍后再试。, so an entry is never written
without the installation it belongs to; an entry of another installation is not carried over by the edit. The input window's use of the
keywords is PR 2's; this file is where it reads them.

`plugins/disabled.txt` (`install::DISABLED`): the plug-ins the person turned off with 停用, one id per line, the
file the plug-in panel (#61) reads to skip them; nothing else holds the enabled bit. It is read line by line (white
space around an id, blank lines, a repeat and a line that is not an id are passed over) and written whole: the ids,
each with a line feed, into `disabled.txt.tmp`, then renamed over the list in one step (`Fs::replace`), so a failure
leaves the list as it was and the page says 设置未保存。. A removal takes the id off after its commit; a new
installation (no folder and no backup of the id) takes a leftover id off before anything is placed, and installs
nothing if it cannot (`Failure::List`); a start takes off the ids whose folder is gone. An update keeps the id.

**One that asks before it goes** (2026-12-30, the owner's; `plugins/farewell.rs`). A plug-in may leave something behind that FinalTools does
not know of: data in a folder of its own, or a change to Windows that the person made with it. With a `removal` in its manifest
(`native.md`, section 2) it says so itself:

1. While it runs, 移除… only says that it is to be closed first. It is not ended, in the background or not.
2. 移除… then asks nothing on the page. FinalTools starts the plug-in's program with `removing` and waits, however long the person
   takes. The page says where the question is. 取消 there ends the program and the removal; 不再等待 ends the program and goes on as
   without an answer (4), for one that never says anything. Everything else on 我的扩展 goes on; one plug-in is asked at a time, and it is
   not updated meanwhile, by itself or otherwise.
3. It answers whether it goes. Keeping or deleting its own data is between the person and the plug-in, which does it before it answers. If it goes, the removal is the one above, once no other step is under way, which the page says; there is no 取消 then, since the data may be gone. If
   it was opened again meanwhile, it stays and the person is told to close it.
4. Without an answer (it does not load, may not run, does not start, hangs over the message or ends) the page says that, with the manifest's text, which
   is read even where the rest of the manifest is refused, and asks: 移除 or 取消. So a broken plug-in can always be removed.

The uninstaller does the same for each of them before it takes any file away (`docs/05-installer/design.md`): all are closed first, then each is asked, and the
first that is to stay ends the uninstall. What one before it deleted by then is gone. A silent uninstall asks nobody.

**One that is closed first** (`close_first`, 2026-12-30). 更新, 全部更新 and 立即更新 do not end it: they say that it runs, that the version there can
be used on, and to close it. For 更新 that is said before the package is fetched, and looked at again when it is here. 自动更新扩展 waits for as long as it runs, idle or not.

## 5. When it connects

Only when 商店, on which 管理中心 opens, or 我的扩展 is opened (the owner's wish of 2026-12-26, so that a new plug-in shows without a press; not when the list in hand
is less than ten seconds old, the list or 全部更新 is on its way, or the person comes back from a plug-in's page), when 刷新 or 检查扩展更新 is pressed, when 安装 or
更新 is pressed in the question that asks first, or 更新 or 全部更新 on 我的扩展, or 立即更新 in the input window (and 安装 on 快速设置, which fetches the index first), or at a start while plug-ins the person chose in the
installer are still to come (`setup-choices.txt`, `docs/05-installer`): the choice was the press. Such a plug-in goes
the store's own checked path; one that could not be had is tried at the next starts, five in all, each counted in the file before anything is fetched (where it cannot be,
nothing is), and said once, each with its own reason; a start with 允许连接扩展商店 off is not one of them; and for 自动更新扩展, below. Never while 允许连接扩展商店 is off (the page says so and points at 设置 › 常规),
never in a development build as the update module places it (`policy::place`), never without the public key. The pictures the index names (section 2) are fetched while the store or a plug-in's page shows, that
plug-in's own first, four at a time, each taken only at its announced size and SHA-256, with no cookie and no name of the person's;
leaving the store, or turning 允许连接扩展商店 off, stops them. They are kept in memory alone (the screenshots until the store is left, the icons
until the program ends), and one that cannot be had leaves its place empty.

The pictures of what is new (`PluginsAct::New`) are only those the page needs: of the large cards the one that shows, the two beside it and the
one it came after; on 新鲜事 the small ones in sight or within half a page of it; on a page of its own that card's and those beside its texts.
When others show, those go before what is still waited for, and nothing under way is begun again. Only these are kept
decoded, so there are never more than four large ones; of each one fetched the file stays, packed, until the store is left, and it is made again from that
without a request. One that could not be had is tried again when a page of the store next opens. A picture beside a text is cut
to its place from the top down.

**安装 and 更新 of one plug-in** (2026-12-29, the owner's; before, one step at a time; `plugins/getting.rs`). Each press stands on its own:
others can be asked for while the first are on their way, from the store, a plug-in's page, 我的扩展, 服务 and 快速设置. Up to four packages come side by side
and the others wait in turn, marked 等待中…; each is put in place on the window's thread as it comes, so never two at once. One that
fails holds up no other, and each row keeps what came of it until nothing is under way and the next step begins. While a plug-in is on its way it is not
removed or changed; the others are. If the list was fetched anew meanwhile, only a package that it still names, by version and SHA-256, goes in.
The index and 全部更新 stay one step at a time: neither begins while the other runs, and no install begins while the list is on its way (请等待当前操作完成).
自动更新扩展 waits until nothing asked for is on its way, and the program does not restart on its own before that.

The threads deliver to a mailbox
and post `WM_PLUGINS`; a result after exit is dropped (`stop` sets the flag and waits up to two seconds). Each step has
a stop of its own, looked at before every request, before every hop of a redirect is sent, as soon as each answer
comes, and before every chunk: leaving the 插件 pages (another page, or the window closed) sets it for an index
fetch no such chosen plug-in waits for, so the signature is not asked for once the page is gone, while a package being fetched for an install the
person confirmed goes on; turning 允许连接扩展商店 off sets it for every one, the index or a package, lets those that wait go, and what such a
step brings is dropped, even whole: nothing is installed, and the page says 已停止下载插件包。 A failed index (unreachable, a status, unverifiable) is said
on the page and not retried on its own before the page is opened again. The rows there were stay on both pages while the next list is on its way. When a list is already in hand, a failed 刷新 or 检查扩展更新 keeps it on
the page under 刷新失败 and the reason; it is never shown as freshly fetched.

**全部更新** (2026-12-25, the owner's; `plugins/together.rs`). One press on 我的扩展, or over the rows of 商店, brings in what 自动更新扩展 would
(`auto::update_of`), now and whichever way that switch is, through the same fetch, checks and `install_recorded` as 更新. The packages are fetched and
checked side by side, up to four at a time (2026-12-28, the owner's), and wait in memory; they are put in place one after another, the smallest first. As with 更新, a plug-in in use is ended for it, unless it is one that is closed first (section 4). What the person confirms one by one stays under 有更新:
a version that starts to run all the time, and a folder put there by hand. One that fails holds up no other. Leaving the pages does
not stop them; turning 允许连接扩展商店 off stops those on their way and all after them. The folders are read again before each: one that is gone or
another by then is left alone. What came of them is said once, at the end:
what was updated, what was not and why (every one that was stopped or left alone among them), and what is left to be updated on its own.
立即更新 in the input window (2026-12-28, `docs/06-update/design.md`, "In the input window") is the same press from there: it shows while the list in hand has such an update. It fetches no list itself.

**自动更新扩展** (2026-12-24, the owner's; it replaces "never on a clock"). While it is on, with 允许连接扩展商店 on and at least one
plug-in here that the store installed, the index is fetched when none was in this run, or when the one in hand is an
hour old (the owner's, 2026-12-29; six hours before; every time here is on a clock nobody can set). The update's timer asks once a minute, so the first is a minute after the start. A newer version is fetched
and installed while the person is away (no key or mouse for a minute, neither the input window nor the history up) and the
plug-in is not in use (no panel open, not at work, no window of its own): installing ends its process, on the window's
thread. When the person comes back before the package is here, it waits in memory for the next such minute (so does one whose plug-in is in use by then; either switch turned off lets it go), and then goes in only
if that is still the next step and the list names the very same package; else it is fetched anew. It goes through the same fetch, checks and `install_recorded` as 更新, so the
keywords, 停用 and 在后台运行 stay.

- A version that starts to run all the time, or that does more with a service of the person's (`apps.md`, section 2), waits for them.
- Only a folder the store made (`Found::from_store`) is updated. One put there by hand is the person's own work, even one they allowed.
- A version that runs all the time where the installed one does not is left on 我的扩展, where the person confirms it.
- One made for an earlier host API is brought over, since it does not run before that: to the same version or a newer one,
  never an older one, and not when its version cannot be read.
- A failure is logged and not shown. The next step waits an hour, also after a 刷新 that failed, and a version is tried three times in a run. What was
  updated is said on the 插件 pages and in the next input window (`docs/06-update/design.md`, "In the input window"), and by no notice.
- Leaving the pages does not stop such an index fetch; 刷新 pressed meanwhile takes it over, with its failure shown.
  Turning either switch off stops the step under way.

## 6. The pages

Three pages of 管理中心 (`PageId::PluginStore`, `PageId::PluginPage`, `PageId::PluginsInstalled`), each beside the column of pages
(2026-12-29, the owner's wish; the first two had the whole window since 2026-12-24). 管理中心 opens on 商店.

**商店** (laid out anew 2027-01-01 to the owner's plan, `news.md`). Over the page,
which scrolls under them, stand the tabs: 发现, one for each category that something in the list is in, and 全部, with the button that
fetches the list again at their end. They fold onto a second line where the window is too narrow for one. A tab is a place of its own:
it keeps how far down it was. 发现 shows the first four of each category in the list's order, each part with 查看全部 to its tab, and
last those of no category (其他; a list from before there were categories is one part without a title). Over them stand the collections, two
side by side; over those, while an update waits, which plug-ins, and 全部更新 (section 5), or 查看, to 我的扩展, where each of them has to be answered for;
and first of all what is new.

**What is new** (`Item::Board`, `ft-ui/src/centre/news.rs`). One large card shows at a time, in the two colours the index gives it, the same in the
light theme and the dark one: whether it is a new plug-in or a feature, when it came and with which version, the title, the line or the three points,
the plug-in with the button its row would have, and the picture. Under it is the icon of each card, and 全部新鲜事 at the end, which is there without
a card too while there is something on that page. The next card comes by itself after five seconds, and not while the
pointer is on the page, the keyboard is on the cards, they are scrolled away, the window is not in front, something lies over the page, or Windows has
动画效果 off; then a card chosen by hand comes without the slide. The card that shows is known by what it is of, so it stays while the list is fetched anew and when
the way leads back. A press on a new plug-in's card opens its page, on a feature's the page that tells of it (更新介绍): the card, whose
it is with its button, how it was and how it is, what changed, each beside its picture, what to do, what has to be there first, the whole
of what the version changed where that version is still the one listed, and 查看详情. FinalTools' own have its logo, and 更新, which leads to 关于, while
the program that runs is of an earlier version; otherwise no button. 新鲜事 has all of it under 今天, 昨天 and 更早: small cards, and as rows the plug-ins with a version
of the last 30 days and no card. A collection opens the rows of its plug-ins. All of these are `PageId::PluginPage` (`Place` says which), so the way
back leads through them one at a time. Today is this computer's date.

The window's own box searches the store (live, on id, name, author, description, keywords, the page's texts and those of its news, in
either language). While something is looked for no tab is marked; what is found begins at its top, with how many there are, and each row has the
first screenshot of its plug-in under it. Those are fetched once the same ones have been shown for 300 ms, and kept small until the store
is left. A tab, or 查看全部扩展 where nothing was found, empties the box.

Two rows stand side by side where the page has 640 units, else one (`Item::Goods`). A row has the icon, the name, a line
(`Page::summary`, else the description; two lines at the most) and one button. No version, no keywords: those are on the page. The button is a word: 安装, 更新,
重新安装, or 打开, which brings the plug-in up in the input window; one that is turned off, or has no panel, has 管理 there. The line under the name says 需要更新
FinalTools or 扩展尚未更新 where that is why there is none. With no row to show, the page says why (fetching, not reached, the
store off, nothing found) and offers 重试 or 查看全部扩展 where that helps. How many the store has, how long ago the list was fetched (or that a refresh failed) and the source are said once, under the rows.

**A plug-in's page.** A press on a row, or Enter in the box for the first one found. The icon, the name, its line, 安装, 更新 or 打开,
管理 for an installed one, and what to type. Then four facts side by side, two and two where it is narrow: what to type (the
person's own first keyword once installed), whether it goes online (`Page::online`; left out where the entry does not say), whether it runs
all the time, and its size and version (an update: the one installed → the one listed). For 30 days after a feature came, 更新了什么 with its three
points, and the way to 更新介绍. Then the screenshots, each
made large by a press, with the arrows to the next; what it does, beside what the listed version changed and when it came out;
under 隐私与运行 what it connects to and what it does in the background, in its maker's words; under 信息 who made it, what it needs, what it costs, its other keywords, and its source code, which
opens in the browser; and under 同类扩展 up to four others of its category, as rows of the store. A fact nobody gave is left out.
A plug-in without a page of its own shows its manifest's words.

Back says where it leads, and leads one step at a time: to the page it was opened from (a plug-in's with its 同类扩展, 更新介绍, 新鲜事, a collection), and in the end to the store as it was left (the
tab or 搜索结果, the place and the row) or to 我的扩展, whichever the first was opened from.

**What asks first.** 安装 and 更新 on either page open a question over the window: the version, the size, who made it,
此扩展会在后台持续运行 where it does (or, for an update that starts to, that the installed version does not), and
扩展以你的身份运行，可以访问你的文件、网络和其他程序。请只安装你信任的扩展 (`text::TRUST`). The keyboard is on 取消, so a second Enter
installs nothing. So every install and update there is two presses, never three, and nothing is fetched before the second. The
version confirmed is the one shown; a list that lists another closes the question.

What a step does stands on its plug-in's row and on its page: a ring in the button's place that fills as the package comes (the pages are told at most twenty times), or goes round while it is not known how much has come (and stands
still where the person turned 动画效果 off in Windows), then why it failed, or that it is
installed and the keyword that opens it. It goes when another plug-in is asked about or another step begins; only a failure is
still said when the page is next opened. While that row is not among those shown it stands over the rows, and never in both places.
What is wrong whatever the plug-in (`PluginsNow::alerts`: `plugins.json` not read or not written, `disabled.txt` not read) stands at
the top of the page, apart from it.

The arrows walk the rows as they are seen, side by side and from part to part, Enter opens one, Tab reaches its button. Esc takes one step back at a time: the question or the picture
closes, then the search empties, then the window goes back.

**我的扩展** (已安装 until 2026-12-28). The installed ones are listed under the page's own row in the column of 管理中心 (`NavPage::fold`,
`plugins::fold`), so the page beside it is all about the one chosen (the owner's wish; before that they had a column of their own
between the two). Those an update waits for come first, and those that do not load last, each with its icon, its name and a second line only
where there is something to know: the version it can go to, or a mark (尚未允许 / 状态未知 / 已停用 / 无法加载 / 需要更新插件).
The list is open while the page shows; a second press on 我的扩展 closes and opens it. It is one Tab stop, and the arrows walk it.
The box at the top finds plug-ins too, from any page (name, id, keywords): the list is then open on those found, and Enter or a press goes to
one. Beside the page's title stand 检查扩展更新, which says so while the list is fetched, and before it
全部更新 (section 5) while there is one it would bring in; no question comes first, since these are the updates that come unasked while 自动更新扩展 is on. How many updates wait stands beside 我的扩展 among the pages. One is always
chosen: the one the person came for, else the first. With no plug-in at all nothing is listed and the page leads to the store. For the one chosen: its name, version and 在商店查看, 启用, the switch 在后台运行 for one made
to run all the time and 在输入栏显示 for one that shows something there or over it, its memory and 结束 while it runs (`native.md`, section 5), the keywords field
with 保存关键字 (Enter saves too; a refusal shows under the
field, Esc puts the saved text back) and 恢复默认关键字, then 移除…, which asks inline (确定移除…,
移除 and 取消, the keyboard on 取消), unless the plug-in asks itself (section 4). Under it, where it does not scroll away: 打开, and 更新 beside whether the new version runs all the
time, what a plug-in can do and the source. An update whose new version runs
all the time, as the installed one does not, asks as the store does; any other installs on the press, since what it does stood beside it.
A folder that does not load stands
apart: no version (商店 never offers it an update; its row there says why it does not load and its button is 重新安装), nothing
to enable, no keywords; its details say why, and offer 重新安装 (the index's version, with the lines of a
first install) when the index lists a version this build runs, or say why not (no list yet, not listed, a
later FinalTools needed), and 移除… always. One made for an earlier host API is not broken: marked 需要更新插件, it offers 更新,
and what it saved stays. A folder put there by hand says 不是从商店安装, and is not started until 允许运行 was pressed under
what a plug-in can do; one installed from the person's own files (section 9) says it too and may run. Where the store lists the same version as either, or an earlier
one, 换回商店版 puts that in its place, after a question; a later one is an update. 从文件安装… stands at the page's head, and is there with no plug-in installed too. Every enabled button acts, leads to another page, or opens a question whose buttons act; an
install the app cannot start says why (the list changed, 商店列表里没有这个插件。). 常规 has 允许连接扩展商店 under the update's switches, and under it, while it is on,
自动更新扩展; each is written to `plugins.json` before the switch moves. 截图与贴图, which is built in, is turned on and off on its own page in 设置.

## 7. Tests

- 自动更新扩展: the rules in `ft-plugin-store` (`auto`: when the list is fetched, which folders and versions go in, the waits
  and the tries), and the steps in `ft-launcher-win` (`plugins/auto.rs`) against a loopback server: found at once and installed only
  once the person is away, a package that waits, one let go, a failure that is not shown, 刷新 taking a check over, the switch.
- 全部更新: the steps in `ft-launcher-win` (`plugins/together.rs`) against the same server: fetched side by side, put in place one after another, one that fails,
  those left to the person, the store turned off meanwhile, a press during another step.
- 安装 of several: `plugins/getting.rs` against a server that answers none before all there is room for are asked for: side by side, the next once one is in,
  one that fails, the store turned off, a list fetched anew meanwhile, beside 全部更新, from 快速设置.
- From the person's own files: `plugins/handed.rs` (a folder and a zip, each with the plug-in at its root or in its one folder; what is refused and why; the
  store off; the answer to an earlier question, one that comes after the pages were left, and one while the store's version is coming; the way back to the store's version, and that
  no update goes over it meanwhile), what is asked on each of the three pages, and in `ft-ui` the window taking files only for a page that wants them and not under a question.
- `ft-plugin-store`: the zip reader's every refusal (device names, local headers that differ from the
  directory, a data descriptor's zeros among them, a zip64 end record or locator behind a classic record that fits), each its own test (names, case-only repeats, counts and
  sizes, the ratio, the announced size and the CRC, encryption and methods, zip64 markers and disks, headers that
  do not line up); the index's addresses, the asset rule, a good index back to its file, each entry rule and the
  index's own; the signature file; the package without each of its parts and against a differing entry, field by
  field, one that is no 64-bit Windows program, and one of API 1; the record and the keyword rules; the catalogue's search and standings (a folder
  that does not load among them); the texts; the installer's first install, update, a device name or a bad name
  refused before anything is written, each failing step's rollback, removal (a refused rename touching nothing, a
  refused delete finished at the next start), a backup put back at start (after a cut between the renames, after
  `Lost`), a put-back that fails keeping the only copy, `disabled.txt` (one id a line, read as a hand writes it,
  written whole, a refused write or rename leaving it as it was; an update keeping the id, a removal taking it off,
  a leftover taken off by the next new installation or refusing it, a start taking off the ids that are gone), a removal after an update whose backup stayed not coming
  back, the settings forgotten only for a plug-in that is gone and kept apart by the mark, a query the disk cannot
  answer changing nothing (a staging listing, whether a folder is there, a mark, `disabled.txt`; the real disk's
  answer to a name it cannot look up is an error), an install that cannot tell a waiting backup from nothing
  changing nothing, a start giving an entry to a plug-in whose install was never written, keywords edited between
  two starts bound to the folder's mark (none set while it cannot be read; an entry that names no installation
  given the mark by the healthy start), `plugins.json` read and
  written through the disk, the scan, the real disk once in a temporary folder, and the sequences above
  (`every_refusal_and_cut_in_install_update_and_remove_sequences_keeps_the_invariants`); the redirect hosts; the
  update that starts to run all the time; a folder's rename that waits for a file in it somebody reads.
- `ft-update-win`: `get_guarded` against a loopback server of the test's own (hops followed on the same server, a hop
  elsewhere refused before it is sent, a loop ended at the limit, no `Location`, a stop before the first request, a
  stop that comes while a hop is under way sending no further hop),
  and `get` still following as WinHTTP does.
- `ft-launcher-win` (unit tests, no window): the index taken only signed by the key and well formed (another key, a
  byte changed, a bad or missing signature file, 404, a signed index whose shape is off, the network down, a status,
  an oversize body) and the package only whole, hashed and matching, both over an in-memory server; a stop while the
  index comes sends no request for the signature; a failed refresh keeps the list with its failure; the redirect
  rule of a normal and a test build; 停用 and 启用 writing `disabled.txt` (a write that fails said, 移除 taking the id
  off); a `disabled.txt` that cannot be read keeping the last one read or showing 状态未知, and a `plugins.json` that
  cannot be read, or cannot be understood (not JSON, an unknown format, a byte that is not UTF-8 in a keyword), kept byte for byte through a start over a
  plug-in it would record and through every save, with the store off; keywords saved bound to the mark, refused
  with 请稍后再试 while it cannot be read; a picture taken only when it is the file the index names, and which are wanted in what order, those of what is new before the rest and each fetched once; the switch turned off while a package comes from a loopback server (no request
  after it, nothing installed, a whole package or index that came before it dropped too); an install of what the
  list does not have saying so; the pages:
  opening 商店 or 我的扩展 fetches unless the list is fresh, search, the categories and 发现, the small screenshots of what is found, others like a plug-in and the way back from them one by one, how much of a package has come, what asks before an install, where each press leads and what is as it was left on the way back, a
  plug-in's page with its pictures, facts and screenshots, what is new (`plugins/tests/news_tests.rs`: the cards, their order and where each leads, the card that shows
  staying the same one, which pictures are asked for, the page of a feature, 新鲜事 by its days, a collection, the way back through them), the pages keeping their list while another is fetched,
  a step told on its own row once, why the page does not connect and that it offers
  nothing then, a later and an earlier host said, 我的扩展's order, search, enable, update, remove after its confirm, the
  keywords saved on Enter and checked first, a step under way disabling the buttons, an update that starts to run all
  the time asking first on either page, one made for an earlier FinalTools offering 更新, a folder made by hand allowed, 刷新失败 over the old list, leaving the pages telling the app once, the keywords field
  following an update unless typed in, a plug-in whose state is unknown marked 状态未知 with nothing to turn on or
  off, a folder that does not load shown apart with 重新安装 or 移除 (and why not),
  every enabled button of the pages coming to something; the centre's rail and tabs.
- Nothing connects to a network beyond loopback servers the tests start, and nothing touches the real data folder.

## 8. The walk (by hand, a release build with `desktop-tests`)

`cargo run -p ft-launcher-win --example local_store -- <folder>` writes a key pair, a signed index of one shell
plug-in (a program that does not answer) and its package into `<folder>` and serves them on a loopback port; its output
names the lines for `store-test.txt`. `<folder> <port> <how many> <seconds>` makes several, each of whose packages takes that long: 安装 on one after
another shows up to four rings that fill and the others 等待中. `<folder> <port> 1 <seconds> <a store>`, where `<a store>` holds an `index.json` and the pictures it names, lists those plug-ins with
their pages and pictures, each with the empty package, and its `news` and `collections`: what the pages look like with real texts. A release build with the test feature (the only build whose key can be the
test's) started with `--data-dir` on a folder holding that file: 管理中心 › 扩展 › 商店 lists the plug-in, 安装 and then 安装 in the question put it
under `plugins/<id>/`, 我的扩展 shows it, 启用 off and on moves the mark, 移除… asks and removes the folder and the entry.

## 9. From a folder or a zip (2027-01-02, the owner's wish)

A plug-in somebody made, or a version the store does not have yet, goes in without the store. Its folder, or a zip of it, is let go anywhere over 管理中心
while 商店, a plug-in's page or 我的扩展 shows; the whole window says 松开，从文件安装扩展 while it is held. Without the pointer, 从文件安装… on 我的扩展
says what can be chosen and leads to Windows' own dialog for a folder or for a zip. Needed is neither the store nor the network: it works with 允许连接扩展商店 off, and in a build that has no store.

**What is taken.** One folder or one zip at a time. `plugin.json` lies at its root, or in the one folder in it that has one, as a folder packed whole comes. The files beside it
are the plug-in, as in a package of the store's: it is held to the same manifest, the same program check and the same limits (section 3), but
not to an index entry, a hash or a signature, since there is none. Folders beside `plugin.json`, and names no package may have, do not
come along; the question names them, except those that begin with a dot. So the folder a plug-in is built into can be used as it is, if no more than the plug-in's files lie in it.

**What is asked.** The files are read on a thread and kept in memory, and what is installed is what was asked about, even if they have changed or gone since. The question
says the version, the size and the author the manifest gives, that it is not from the store and nobody has reviewed it, which version it replaces, whether it runs all the time,
whether it asks for more than the one it replaces, `text::TRUST`, and where it came from. The keyboard is on 取消. What is no plug-in says why in the same place. Leaving the pages drops the question.

**What becomes of it.** It goes in by the steps of section 4, whole or not at all, over the same id. Keywords, its place among the disabled and its data stay. `plugins.json` holds `allowed` and not `placed`
for it, as for a folder put there by hand that was allowed: the yes to the question is the 允许运行. So it says 不是从商店安装, and neither 自动更新扩展 nor 全部更新
touches it. What the account was asked for by the version before is asked anew. The way back is 更新 where the store's version is later, else 换回商店版 (section 6).
