# 08-plugins: the store, installing, and the 插件 pages (plug-ins PR 3, 2026-12-19)

The owner's ruling of 2026-12-18 (recorded outside the repository): the store is a public GitHub repository,
`finalseries/FinalTools-plugins`, whose index the owner signs with the release key; listing a plug-in is a pull
request to that repository, which the owner reviews and merges. This document covers the third pull request: the
index and the package formats (fixed with the plug-in repository's tooling, PR 4), fetching and verifying them
through the update module's adapters, installing into the data folder, `plugins.json`, and the management centre's
插件 function with its two pages. The WebAssembly host (PR 1), the panel (PR 2) and the first official plug-in
(PR 4) are other documents' matter.

## 1. Shape

| Layer | Crate | What |
| --- | --- | --- |
| Pure logic | `ft-plugin-store` | `index` (the signed list), `zip` (the archive, read with limits), `package` (the archive against `plugin.json` and the index entry), `install` (staged, whole or not at all, over an `Fs` trait), `record` (`plugins.json`), `catalog` (what the store page lists), `text` |
| Network and crypto | `ft-update-win` | `http::get_guarded` (WinHTTP, added for the store: redirects checked hop by hop), `crypto::sha256` and `crypto::verify_p256` (CNG); `http::get` and `get_to_file`, the update's, are unchanged |
| Service | `ft-launcher-win/src/app/plugins.rs` | The state, the two short-lived threads, `WM_PLUGINS`, the pages' hooks, the 常规 switch's hooks |
| Screens | `ft-launcher-win/src/centre/plugins.rs` | 商店 and 已安装 as items of the centre window, with `ft-ui`'s existing components |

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
"permissions": { "files": ["read"|"write"], "net": [host…] }?, "icon"?, "package": { "url", "size", "sha256" } }`.
The id, name, version, author, description, keywords and permissions follow `plugin.json`'s rules exactly:
`index::decode` runs `ft_plugin_core::manifest::check` over them (with a stand-in entry name), so there is one rule
set. The id is unique in the index. `api` is the plug-in's host API, per entry, so an older FinalTools can tell which
entries it may install once the API moves: an entry for another API is listed with 需要更新 FinalTools 才能安装此插件
and no live button. Unknown fields are ignored.

`package.url` must be a release asset of the plug-in repository: `<releases>/download/<tag>/<file>`, exactly two
segments of 1 to 128 bytes of ASCII letters, digits, `.`, `_`, `-`, neither starting with `.`, no query, no fragment
(`index::is_asset`; the recommended tag is `<id>-v<version>` and file `<id>-<version>.zip`). Both addresses are read
with `ft_plugin_core::url::parse`, the parser every request goes out with, and the scheme, host and port as written
must be the repository's. `size` is 1 to 64 MiB
and `sha256` the zip's SHA-256 as exactly 64 lower-case hexadecimal digits (upper case, another length or anything
around them is refused). `icon` is optional and follows the same rule with a `.png` name;
PR 3 checks it and does not fetch or show it (the list row has no picture).

`index.json.sig` is one base64 line (standard alphabet, padded, at most 1 KiB, one line feed after it allowed and no
other white space anywhere, a carriage return or a second line feed among it): the 64-byte `r‖s` ECDSA P-256
signature over the SHA-256 of `index.json`'s bytes as served, byte for byte, with the key of
`ft_update_core::key::PUBLIC_KEY`. The app fetches both, hashes the index's bytes with `crypto::sha256`, checks the
signature with `crypto::verify_p256`, and only then reads the shape. A test build takes its key and its loopback
server from `store-test.txt` in the data folder (`url\t…`, `key\t…`), as the update takes `update-test.txt`; a normal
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

Inside: `plugin.json` (checked as the host checks it), the `.wasm` it names (first bytes `\0asm`), the `.png` it
names if any, and anything else at the root (a licence, a readme). The manifest must say what the index entry said,
field by field: id, version, api, name, author, description, keywords, and the permissions as written, both lists
in their order (`package::matches`; `["write", "read"]` is not `["read", "write"]`). The
store page showed the entry's permissions before 安装 was pressed, so a package that asks for more is refused with
the field named, however good its hash.

## 4. Installing, updating, removing

`install::install` over an `Fs` (the real disk is `StdFs`; the tests drive a disk in memory that fails one chosen
operation): the staging folder `plugins/.staging/<id>-<nonce>/` is made and the files written; the folder there
(an update) is renamed to `plugins/.staging/<id>-<nonce>.old`; the staging folder is renamed to `plugins/<id>`; the
old folder is removed. Each failure undoes what came before: a write that fails removes the staging folder; a
set-aside that fails removes the staging folder and leaves the installed version; a placing that fails puts the old
folder back (and says `Lost` if even that fails, the one case that leaves no version under the name).

A crash or a power cut between the two renames, or `Lost`, leaves the installed version only as `<id>-<nonce>.old`.
`clean_staging` at start first renames such a folder back to `plugins/<id>` when nothing is under that name (the
latest, if there are several), and only then removes everything else under staging (unfinished staging folders,
set-aside folders whose id has a folder again, removed plug-ins). What it cannot remove (a file held open) is left
for the next start.

`remove` commits when the folder is renamed to `plugins/.staging/<id>-<nonce>.gone`: a rename that fails (a file of
the plug-in held open, which Windows refuses to rename) changes nothing, keeps the settings and is said on the page;
after it the plug-in is out, its settings go, and the renamed folder is removed, or left for `clean_staging` at the
next start if part of it cannot be removed now. Nothing is ever deleted in place under the plug-in's name. `scan` lists every folder named like an id with its manifest
checked (the id must be the folder's, the module must be there); a folder that does not load is shown as 无法加载
with the reason and can be removed.

`plugins.json` in the data folder (`record`, `{ "v": 1, "data": { "store_allowed": true, "plugins": { "<id>": {
"enabled": true, "keywords": […]? } } } }`): the switch 允许连接插件商店 (on by default) and each plug-in's enabled bit
and the keywords the person chose over the manifest's (checked as the manifest checks them: 1 to 8, each 1 to 32
characters without white space, distinct; the field splits on white space only, so a comma is part of a keyword).
Keywords saved that are the manifest's own are stored as no choice at all, so they follow the manifest when an update
changes it. Removing a plug-in removes its entry. The input window's use of the
keywords is PR 2's; this file is where it reads them.

## 5. When it connects

Only when 商店 is opened with no index fetched in this run, when 刷新 or 检查插件更新 is pressed, or when 安装 or
更新 is pressed; never on a clock. Never while 允许连接插件商店 is off (the page says so and points at 设置 › 常规),
never in a development build as the update module places it (`policy::place`), never without the public key. One
step at a time: a second press while one runs is answered with 请等待当前操作完成. The threads deliver to a mailbox
and post `WM_PLUGINS`; a result after exit is dropped (`stop` sets the flag and waits up to two seconds). Each step has
a stop of its own, looked at before every request and every chunk: leaving the 插件 pages (another page, or the
window closed) sets it for an index fetch, so the signature is not asked for once the page is gone; a package being
fetched for an install the person confirmed goes on. A failed index (unreachable, a status, unverifiable) is said
on the page and not retried on its own. When a list is already in hand, a failed 刷新 or 检查插件更新 keeps it on
the page under 刷新失败 and the reason; it is never shown as freshly fetched.

## 6. The pages

商店: the source line, a search field (live, on id, name, author, description and keywords), 刷新, the status line
(fetching, fetched n ago, why not), the list (name; version · author · description; a mark 已安装 / 可更新 / 需要更新
FinalTools), and for the selected row its details, the keywords, the permissions as a sentence (`text::permissions_line`),
插件在沙盒中运行，只能读取你交给它的文件, and 安装 or 更新. 已安装: 检查插件更新, the list (a mark 已停用 / 可更新 / 无法加载),
and for the selected row its details (with an update: the new version's permissions from the index, what it adds
over the installed version, the source line and the sandbox note, as before a first install), the keywords field
with 保存关键字 (Enter saves too; a refusal shows under the
field, Esc puts the saved text back) and 恢复默认关键字, then 停用/启用, 更新 and 移除…, which asks inline (确定移除…,
移除 and 取消, the keyboard on 取消). An update (更新 on 已安装, or on an updatable row of 商店) whose new version asks
for permissions the installed one lacks asks first, inline: the added permissions, the source, the sandbox note,
确认更新 and 取消 (the keyboard on 取消); the version confirmed is the one installed, and a list that changed under
the confirm closes it. An update that adds nothing installs on the press. 常规 gains 允许连接插件商店 under the update's switches, written to `plugins.json`
before the switch moves.

## 7. Tests

- `ft-plugin-store` (46): the zip reader's every refusal (device names, local headers that differ from the
  directory, a data descriptor's zeros among them, a zip64 end record or locator behind a classic record that fits), each its own test (names, case-only repeats, counts and
  sizes, the ratio, the announced size and the CRC, encryption and methods, zip64 markers and disks, headers that
  do not line up); the index's addresses, the asset rule, a good index back to its file, each entry rule and the
  index's own; the signature file; the package without each of its parts and against a differing entry, field by
  field; the record and the keyword rules; the catalogue's search and standings; the texts; the installer's first
  install, update, a device name or a bad name refused before anything is written, each failing step's rollback, removal (a refused rename touching nothing, a refused delete
  finished at the next start), a set-aside version put back at start (after a cut between the renames, after
  `Lost`, the latest of two), the scan, and the real disk once in a temporary folder; the redirect hosts; the
  permissions an update adds.
- `ft-update-win`: `get_guarded` against a loopback server of the test's own (hops followed on the same server, a hop
  elsewhere refused before it is sent, a loop ended at the limit, no `Location`, a stop before the first request),
  and `get` still following as WinHTTP does.
- `ft-launcher-win` (unit tests, no window): the index taken only signed by the key and well formed (another key, a
  byte changed, a bad or missing signature file, 404, a signed index whose shape is off, the network down, a status,
  an oversize body) and the package only whole, hashed and matching, both over an in-memory server; a stop while the
  index comes sends no request for the signature; a failed refresh keeps the list with its failure; the redirect
  rule of a normal and a test build; the two pages:
  opening 商店 fetches once, search, the details and 安装, the marks, why the page does not connect and that it offers
  nothing then, an update offered and a later host said, 已安装's enable, update, remove after its confirm, the
  keywords saved on Enter and checked first, a step under way disabling the buttons, an update that adds permissions
  asking first on either page, 刷新失败 over the old list, leaving the pages telling the app once, the keywords field
  following an update unless typed in; the centre's rail and tabs.
- Nothing connects to a network beyond loopback servers the tests start, and nothing touches the real data folder.

## 8. The walk (by hand, a release build with `desktop-tests`)

`cargo run -p ft-launcher-win --example local_store -- <folder>` writes a key pair, a signed index of one shell
plug-in (an empty WebAssembly module) and its package into `<folder>` and serves them on a loopback port; its output
names the lines for `store-test.txt`. A release build with the test feature (the only build whose key can be the
test's) started with `--data-dir` on a folder holding that file: 设置 › 插件 › 商店 lists the plug-in, 安装 puts it
under `plugins/<id>/`, 已安装 shows it, 停用 and 启用 move the mark, 移除… asks and removes the folder and the entry.
