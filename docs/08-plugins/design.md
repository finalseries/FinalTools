# 08-plugins: the model of a plug-in (2026-12-18, API 2 since 2026-12-23)

What a plug-in is to the program: its `plugin.json`, the messages, the interface tree. A plug-in is summoned by a keyword
typed in the input window and shown as a panel under the input row, drawn by FinalTools with fixed GPUI components from the
plug-in's description. How it runs is `native.md`: a program in a process of its own, with everything the person can do.
The panel is `panel.md`, the store and installing `store.md`.

Until 2026-12-23 a plug-in was a WebAssembly module in a sandbox, with permissions in its manifest. The owner's ruling of that
day ended both; what was decided and measured for them is in this file's history.

## 1. Shape

| Layer | Crate |
| --- | --- |
| Pure logic | `ft-plugin-core`: `plugin.json`, the messages, the interface tree, the frame |
| Plug-in side | `ft-plugin-guest`: a program's `main` around a `Plugin` trait; `examples/plugins/echo`, the example plug-in |
| Host | `ft-plugin-host`: the process, the limits, what turns messages into actions |
| Screens | `ft-ui`: drawing a tree as a panel, events back |
| Services | `ft-launcher-win`: the keyword in the session, file and HTTP requests through the system, the store |

`ft-plugin-core` depends on `serde` and `serde_json` only, both in the lockfile already. It has no operating-system
call: everything the host, the screens and the store agree on is fixed here, and tested here without them.

| Module | What |
| --- | --- |
| `manifest` | `plugin.json`: its fields, the check every manifest passes |
| `protocol` | `ToPlugin` (host to plug-in) and `FromPlugin` (plug-in to host), the request, file and picture ids, the check a plug-in's message passes before the host acts |
| `ui` | `Tree`, `Node`, `Kind` (the components), `Event`, and the tree's shape check |
| `wire` | The frame: a length, the JSON message, the payload |
| `process` | Frames one after another on a pipe, and the messages about the process itself (`native.md`, section 3) |
| `version` | `MAJOR.MINOR.PATCH` |

`ft_plugin_core::API` is the host API version, `2`. A manifest names the API it was built against; a plug-in built
against another is refused with the number, before its program is started. The number moves only for a change an older
plug-in could not read past (a renamed field, a changed meaning); a new component kind, a new message or a new
optional field does not move it, since an older plug-in never sends the new thing and the host defaults what an
older plug-in leaves out.

## 2. `plugin.json`

One per plug-in, beside its program, in the plug-in's folder under the data folder's `plugins/<id>/`. At most 64 KiB.

| Field | Form | Rule |
| --- | --- | --- |
| `api` | number | Must equal `API` |
| `id` | string | 1 to 64 of `a-z`, `0-9` and single `-`, starting with a letter, not ending with `-`, not a Windows device name (below). The folder's name and the key of every record about the plug-in |
| `name` | string | 1 to 64 characters, any script, no control character, no outer white space |
| `version` | string | `MAJOR.MINOR.PATCH`, as `Cargo.toml` writes it; the store orders versions by it |
| `author` | string | As `name` |
| `description` | string, optional | Up to 512 characters, same rules; empty when absent |
| `en` | object, optional | `{ name, description?, removal? }` (2027-01-01): the same texts in English, each by the rule of the one it stands for, and one for each that is there, no more and no fewer. Shown wherever the interface is not in Chinese; the plug-in is found by both names in either language. Without it the texts above are shown in every language. A host from before the field ignores it |
| `keywords` | array of strings | 1 to 8 distinct entries of 1 to 32 characters without white space or control characters; any script. Typed in the input window to summon the plug-in; a person can change them on the installed page |
| `amounts` | array of strings, optional | Up to 256 distinct units, each as a keyword is written but without digits. A number beside one of them summons the plug-in with no keyword, and it is given the whole line (below) |
| `entry` | string | A plain file name ending in `.exe`: ASCII letters, digits, `.`, `_`, `-`, not starting with `.`, no separator, not a device name, at most 128 bytes. Started from the plug-in's folder and nowhere else |
| `panel` | boolean, optional | `true` when absent: choosing the plug-in opens its panel. `false`: it has none (`native.md`, section 1) |
| `hosted` | boolean, optional | `false` when absent. `true`, beside `panel: false`: the plug-in puts a window of its own where a panel would be (`window`, section 4), and choosing it opens a panel like any other. A host from before the field ignores it, and there the plug-in shows its window by itself; `hello` says which host it is |
| `background` | boolean, optional | `false` when absent. `true`: kept running with FinalTools (`native.md`, section 4) |
| `gauges` | boolean, optional | `false` when absent. `true`: shows something at the end of the input row (`gauges`, section 3), and 我的扩展 has the switch 在输入栏显示 for it. Only one with `background` does, since nothing else runs with no panel open. A host from before the field ignores it |
| `strip` | boolean, optional | `false` when absent. `true`: shows a strip over the input window (`strip`, section 3), on the terms of `gauges` and with the same switch |
| `settings` | boolean, optional | `false` when absent. `true`: its own settings are shown in 我的扩展 (`native.md`, section 3) |
| `answers` | object, optional | Absent: the plug-in is asked nothing. `{ attached?, typed?, scripts? }`: it answers in the result list, before it is opened (`native.md`, section 3, 2026-12-31). `attached`, 1 to 2,000: the text the person brought along, up to so many characters. `typed`, `"latin"`: what is typed without a keyword, where it is 3 to 48 ASCII letters, spaces, `-` and `'` and begins with a letter; any other value is as none. `scripts`, a list such as `["kana", "han"]`: what is typed without a keyword in one of those writing systems (2026-12-31). Neither is for the writing of the interface's own language: `latin` is not asked about in an English interface, nor `han` in a Chinese one. `{}`: only what follows its keyword, which every plug-in with the field is asked about. A host from before the field ignores it |
| `large` | boolean, optional | `false` when absent. `true`: its panel gets a window as large as the management centre, 980 by 640 units instead of the launcher's own width (760 by default) by up to 448 (`panel.md`, section 2). A host from before the field ignores it |
| `lines` | boolean, optional | `false` when absent. `true`: what is typed in the input box while its panel is open may have line breaks (`panel.md`, section 5). A host from before the field ignores it, and the box has one line |
| `icon` | string, optional | A plain file name ending in `.png`, same rules as `entry` |

**Amounts.** With `"amounts": ["usd", "$", "日元"]` the lines `100 usd`, `$99`, `1.5万日元` and `(100+20)*3 usd to jpy` show the
plug-in's row, selected, as an exact keyword does. An exact keyword of any plug-in comes before it, a plug-in's name after. The
unit is right after the number or the finished sum (`100 + usd` is none), or right before one; `1,299.50` and `1 299.50` are numbers; width, letter case and
script aside. In a script with spaces between words a unit is only a whole word (`100 usdt` is no amount of `usd`). A plug-in
names only units that are not words a person would search for after a number. A host from before the field ignores it: there the keyword is needed.

Unknown fields are ignored, so a manifest written for a later host still loads where its known fields pass. A
required field that is not there is `Refusal::Missing` with the field's name; a field outside its rule is the
`Refusal` named for it; a file that is not the JSON object of a manifest at all (bad JSON, a wrong type) is
`Refusal::Json`. The store shows the person the checked `Plugin` (name, version, author, whether it runs all the time)
before anything is installed.

**No permissions.** API 1 had a `permissions` field that the sandbox enforced. A manifest that lists anything in it is
refused (`Refusal::Permissions`): there is no such limit now, and nobody is to read one there.

**Device names.** Windows treats `CON`, `PRN`, `AUX`, `NUL`, `COM0` to `COM9`, `LPT0` to `LPT9` (and the console's
`CONIN$` and `CONOUT$`) as devices in any folder, in any letter case, with any extension (`nul.png`), with trailing
spaces or dots, and with the superscript digits `¹`, `²`, `³` standing for digits (`COM¹`).
`manifest::is_device_name` knows them all, and no id, entry, icon or output file name (section 3) is one.

## 3. The protocol

The host speaks first and last. Every message the host sends is something that happened; every message the plug-in
sends is a whole new interface or a request. The requests are services: a plug-in may read a file or open a connection by
itself too. The messages about the process, `done` after each of the host's, and what may be sent unasked are in
`native.md`, section 3.

| Host to plug-in (`ToPlugin`) | When | Payload |
| --- | --- | --- |
| `open { api, record?, app?, answer? }` | The person summoned the plug-in. The plug-in answers with its first tree. `record` says what is kept for it (below): `data { size }`, `empty`, `unreadable`, `failed`. `app` says how the service in its manifest stands (`apps.md`, section 3). `answer`: it was opened from its answer to the `ask` of this number (`native.md`, section 3, 2026-12-31); the whole text follows as `input` | The record (`data`) |
| `input { text }` | What is typed after the keyword, whole, after each change | |
| `event { event }` | A component was used (section 4) | |
| `file { request, outcome }` | Answer to `read`: `data { size }` with the bytes, or `missing`, `too_large { size }`, `failed` | The file |
| `written { request, outcome }` | Answer to `write`: `written { file, name }` (the file's number, like a dropped file's, and its name as written), or `declined`, `too_large`, `failed` | |
| `http { request, outcome }` | Answer to `http`: `response { status, headers }` with the body, or `unreachable`, `too_large` | The body |
| `saved { request, outcome }` | Answer to `save`: `saved`, `too_large`, `failed` | |
| `app { app }` | The service in the manifest's `app` stands differently now (`apps.md`) | |
| `tool { request, outcome }` | Answer to `tool` (`apps.md`) | What the tool gave, as JSON (`done`) |
| `close` | The panel is closing; the program is told to end after it | |

| Plug-in to host (`FromPlugin`) | What | Payload |
| --- | --- | --- |
| `ui { tree }` | The whole interface, replacing the one before | |
| `read { request, file }` | Read a file the person handed over | |
| `write { request, name, beside? }` | Write the payload as a file of that name (rules below), next to the dropped file `beside` names, or in the person's Downloads folder | The file |
| `reveal { file }` | 打开所在文件夹: open the folder of a file this plug-in wrote, by the number `written` gave, with the file selected. Once for each `event` (something the person did), while handling it; at any other time it is passed over. A dropped file's number, or any that is no written file's, stops the plug-in. No answer | |
| `paste` | Put the text where the person was before the input window came up: the panel and the window go, the text is on the clipboard and is pasted once. Where that place is gone it stays on the clipboard and the person is told. As `reveal`: once for each `event`, while handling it. No answer. Only to a host whose `hello` said `pastes` (2026-12-31) | The text: 1 to 16,384 bytes of UTF-8 |
| `http { request, method, url, headers, wait?, after? }` | `GET`, `POST` or `PUT` to an `https` address (rules below); `wait`, how many seconds the server has for its whole headers and again for each part of the body; `after`, how many the host holds the request first | The body (`GET`: none) |
| `save { request }` | Keep the payload as this plug-in's record, replacing the one before; none forgets it. Only to a host whose `open` carried `record` | The record |
| `tool { request, tool }` | Call a tool of the service in the manifest's `app` (`apps.md`). Only to a host whose `open` carried `app` | The arguments, a JSON object |
| `connect` | Show the person where that service is connected. As `reveal`: once for each `event`, while handling it. No answer | |
| `picture { picture }` | An encoded image (PNG, JPEG, GIF, BMP, WebP; the host decodes) to show as a `picture` component | The image |
| `notify { text, level }` | One line, up to 256 characters, shown outside the panel | |
| `gauges { gauges }` | What the plug-in shows at the end of the input row, replacing what it showed before; none takes it away. Up to 5, each `{ icon, rings, text, badge, glow, card, halo, others }` (below). With a panel open or not. Only to a host whose `hello` said `gauges` | The icons, one after another |
| `strip { strip }` | What the plug-in shows over the input window (below), replacing what it showed before; none takes it away. With a panel open or not. Only to a host whose `hello` said `strip` | Its picture(s), or empty |
| `answer { ask, answer? }` | What the plug-in says to an `ask` (`native.md`, section 3), or that there is nothing to say (2026-12-31). With a panel open or not | |
| `front` | The plug-in's own window in the panel was pressed while another program was in front: the input window comes to the front and has the keyboard. Passed over when the panel is no such window. Only to a host whose `hello` said `hosted` | |
| `close` | The plug-in is done; the host closes the panel and ends it | |

**Requests** carry a number the plug-in chooses (`request`, distinct among its open requests); the answer carries
the same number. **Files** are named by numbers the host issues when files are dropped (the `dropped` event) and
when a `write` is done (`written { file }`), in one series; a dropped file comes with its path too, for a plug-in
that opens it itself (`native.md`, section 3). A dropped file's number is for `read` and `beside`, a written file's for `reveal` alone (a `read` of it
is `missing`). A file's number is good until the panel closes.
**Pictures** are numbered by the plug-in; sending the same number again replaces the picture.

**An output file's name** (`is_write_name`): letters and digits of any script, spaces inside, `.`, `_`, `-`, `(`
and `)`, 1 to 128 characters, not starting with a dot or a space, not ending with a space or a dot, not a device
name, and not ending in an extension the host never writes for a plug-in: what Windows runs or the
shell follows or what configures a folder or a program. The list is `protocol::BLOCKED_EXTENSIONS`: `exe`, `com`,
`bat`, `cmd`, `ps1`, `psm1`, `psd1`, `ps1xml`, `vbs`, `vbe`, `js`, `jse`, `wsf`, `wsh`, `wsc`, `hta`, `cpl`, `msi`,
`msp`, `mst`, `msc`, `scr`, `pif`, `lnk`, `url`, `dll`, `sys`, `drv`, `ocx`, `inf`, `ini`, `reg`, `application`,
`appref-ms`, `gadget`, `jar`, `vb`, `settingcontent-ms`, `appx`, `msix`, `diagcab`, `chm`, `hlp`, `library-ms`,
`website`, `search-ms`, `searchconnector-ms`, `xll`, and the disk images that open as a drive, `iso`, `img`, `vhd`,
`vhdx`; compared without regard to letter case against what follows the last dot. The host chooses the folder; the plug-in
never names one. **Where a written file goes** (the coordinator's ruling of 2026-12-19): into the folder of
the dropped file the plug-in names as `beside`, and when it names none, into the person's Downloads folder (the known
folder `FOLDERID_Downloads`); there is no setting. Nothing is ever written over: the name is created only if it is
free, otherwise `name (1).ext`, `name (2).ext`..., so the dropped file itself is never overwritten. A blocked list is never complete, so every file the host writes for a plug-in also carries the mark
of the web (a `Zone.Identifier` stream with `ZoneId=3`), which puts SmartScreen and Office's protected view in front of
it whatever its extension; the Windows side writes it.

**A request's wait** (`wait`, whole seconds, 1 to 300, 15 when left out) is how long the server may be silent, before its
answer and between two pieces of it. It is for a service that works for minutes before its first byte (a picture being
generated). `after` (0 to 300 seconds, none when left out) holds the request before it is sent, for a service that said
to come back later. A request ends at once when its panel closes, however long it may
still wait. Up to 8 requests of a plug-in, held ones among them, are on their way side by side; a plug-in with more to
ask sends the next one as an answer comes.

**A plug-in's record** is what it asks the host to keep: one piece of bytes, at most 8 MiB, the plug-in's own format,
replaced whole by each `save` and handed back as the payload of the next `open`. It is for settings, a key the person
typed and a short list of what was done; files go to the person's folders with `write`. `open` says what the host has:

- `data`: the payload is the record.
- `empty`: nothing was saved.
- `unreadable`: there is one that cannot be opened (damaged, or another Windows account's); the next `save` replaces it.
- `failed`: it could not be read just now. Every `save` is answered `failed` until the next `open`, so what is there is
  not lost to a plug-in that never saw it.

An `open` without `record` is a host from before records: a plug-in sends it no `save`, which it would not know and
would stop the plug-in for. A host from before `wait` and `after` ignores both: it sends at once and gives up after 15
seconds. A plug-in saves when something changes and not at its `close`, where nothing but its own `close` is heard any
more. How the record is kept on disk: `panel.md`, section 6.

**A gauge** is an icon with up to three rings around it. `icon` is how many bytes of the payload are its picture (1 byte to 64
KiB, at most 256 pixels a side); `rings`, the outer one first, each `{ value, level, mark }`: 0 to 100, how far it is filled from the top clockwise;
`info`, `warning` or `error` for its colour; and, left out for none, where a mark stands across it, 0 to 100, which `value` is compared with: how much of the
time is left, for one (an older FinalTools draws none); `text`, up to 64 characters on one line, what it says while the pointer is on it. No ring at all
draws the icon faint: nothing is known. `badge`, up to 2 characters or none, tells it from another with the same icon, and `glow`, left out for none,
says that something of it is over soon: `{ step, left, of, look }`, `step` 1 to 3, louder each; `left` of the `of` hours there were when it
first asked to be seen; and `look`, `stripes` (the default, and what an unknown one is taken for), `crumble`, `dust`, `count` or `fuse`. What a ring counts is the plug-in's to say in the text.
`card`, which a FinalTools from before it leaves for the `text`, says it one thing under another: `title`; `subtitle`, whose it is; up to 4 `lines`, each
`{ left, right, ring, note }`, a limit, how much of it is left, the same as a bar when there is a `ring`, and when it starts anew; and `foot`. Each up to 64
characters on one line. `halo`, left out for none, asks for it to be seen though nothing of it is over: light in the colour of a level, `info` being
blue, where there is no `glow`. `others`, up to 24 and only with a `card`, are more with the same icon, the nearest first, which stand over it while the
pointer is on it, each `{ title, note, rings, badge, glow, halo }`; so an account that needs no place of its own in the row is still a movement away. Only a
host whose `hello` said `stacks` shows `others` and `halo`. Only one whose `hello` said `six` takes six gauges and a third ring: one from before it takes
five and two, and ends the plug-in for more. Where they stand: `panel.md`, section 5.

**A strip** is one line for something that goes on beside what the person types, such as the music that plays
(`ft_plugin_core::strip`). `picture` is how many bytes the payload has (up to 1 MiB; 0, and the plug-in's icon stands there); `title`;
`detail` beside it; `text`, the second line, with `note`, a word before it. `progress`, `{ at, of, moves, seeks }` in milliseconds: the
host counts on from `at` by its own clock while it `moves`, draws a bar when there is an end (`of`), and lets the person move it when it
`seeks`. `lines`, up to 1,000 of `{ at, text }`, take the place of `text` from their moment of the progress on, so the words of a song are
sent once and not line by line; an empty one gives the place back. A line may also have `sung`, `[[ms, letters], …]`: so many of its
characters are sung so many milliseconds after its `at`, evenly from one mark to the next, both rising, up to 20,000 marks in all; and
`under`, what it means in the person's language. The part that is sung then has the full colour and the rest is faint. An older host
ignores both. `buttons`, up to 5 of `{ id, icon, label, strong, enabled }`; `icon` is one of
the host's (`play`, `pause`, `stop`, `previous`, `next`, `close`, `check`, `add`; another is a dot). `choice`,
`{ label, title, items }`: a capsule that opens a list of up to 64 of `{ id, title, detail, on, amount, buttons }`, where `amount` is
`{ value, text }` in 1,000 steps and there are up to 2 buttons `{ id, label }`. With `quiet: true` the buttons and the capsule are there
only while the pointer is on the strip, with the amount of the item that is `on` where that is one alone. Until then the label stands
beside `detail`, and on the right the line that is due, large, over what it means (`under`) or else the next one; it slides under the title as the pointer comes, and
goes back from wherever it is. The picture opens the panel. An older host draws the plain strip, buttons and all. A text has up to 200 characters on one line, a label or note 32. What
the person did comes back as `strip` (`native.md`, section 3): `pressed { button }`, `sought { at }`, `item_pressed { item, button }`,
`item_set { item, value, done }`, which is told while the amount is dragged too. Only what the last strip offers is told, and an older
place of what is dragged gives way to a newer one. Where it stands: `panel.md`, section 5.

**Block layouts.** A host advertising `hello.blocks` also accepts `strip { strip: { picture, layout } }`.
Leave the old fields out. The SDK call is `host.blocks(layout, &[&cover, &other])`. It fills in `picture` (total bytes) and
`layout.images` (the lengths in payload order). Image indices are zero-based. The first picture supplies the tint unless used as a mask.
For an older host use `host.takes_blocks()`, then `host.takes_strip()` for the original form. Both forms still use API 2.
Sending no strip clears either form.

A layout has `height` in logical units, `root`, and optionally `images`, `progress`, `lines` and `edge`. Progress and
lines share one clock, in milliseconds, as above. `edge: true` draws a thin progress track along the bottom of the frame.
Each node has a `kind`, optional `width` (`"auto"`, `"fill"` or e.g. `{"fixed":72}`), optional `high` (0 for natural
height), and optional `click` (`"open"`, `{"press":"id"}` or `{"toggle":"key"}`). A press sends `pressed`, open
chooses the plug-in and a toggle is local. Keep each control's identity stable across updates.

| Kind | Fields and behaviour |
| --- | --- |
| `row`, `column` | `children`, `gap` and `pad` (top, right, bottom, left, all zero by default). `align` across and `justify` along the row or column take `start`, `center` (default), `end`, `stretch` (space between children along the main axis). |
| `divider`, `scroll` | A vertical rule, horizontal with `horizontal: true`. A scroll has an `id`, a viewport height and a column of `children`. |
| `image`, `text` | An `index` cropped to cover the box. Single-line `text` with ellipsis and `style` of `title`, `strong`, `body`, `secondary`, `quiet`, `small` or `badge`. |
| `moving` | An `index`, one for the `dark` theme or none, and `frames { count, fps }`: a picture that moves (`native.md`, section 3), all of it in sight. Ask `takes_moving()` first |
| `icon`, `capsule` | An `icon` as above, also `mute`, `volume`, `minus`, `down`, `expand`, with optional `strong`, `disabled` and `mask` (picture index, only alpha is used). A capsule takes `text`. |
| `slider` | `id`, `value` in 0–1000, optional `neutral`, `muted` and `wheel` (step, 0 disables). Sends `item_set` with that id as `item` and `done` on release. |
| `progress`, `lines` | A bar with optional `remaining` or `times` (elapsed and total). One cue or, with `three`, the neighbouring cues too. The cue that is due, where it is longer than its place, goes along it in the time until the next one and fades at the edges that hide some of it; the host does that by itself. With `sung` it follows the words in place of the time. With `three` and lines that have an `under`, the cue that is due is on top, what it means under it, and the next cue under that. `fallback` is a node for an empty interval. A seekable clock sends `sought` on release or a cue click. A change to `of` cancels a seek in progress and leaves other controls alone. |
| `hover`, `view` | Two alternative nodes. The first chooses `idle` or `over` for the whole surface. A view has a `key`, `closed`, `open` and `reset_ms` after leaving. A `down` icon in a toggle points right while its view is open. Put sizing on the alternatives. |

The host clamps height to 40–128. Limits are 1,024 nodes including alternate branches, depth 16 counting the root,
200 characters per single-line string without control characters, 1,000 ordered cues, 86,400,000 ms, 640 units of fixed width,
128 of height, gap or padding, and 16 encoded pictures totalling 1 MiB (64 KiB per mask).
Slider and scroll ids and view keys are distinct across the tree. Ids use the panel id rules. Overruns are strip protocol errors.
As with the original fields, a picture of no bytes, an unreadable one or one larger than 1,024 pixels on either side leaves just its box blank.
An unreadable mask or one larger than 64 pixels on either side falls back to the built-in icon. The plug-in keeps running.
An unknown kind occupies no space. There are no coordinates, negative margins, stacking, arbitrary colours, filters,
animation controls, scripts, expressions or menus. **Add a block only when at least two kinds of plug-in need it.**

A countdown (倒计时) can run to completion without another message.

```json
{"height":48,"progress":{"at":0,"of":60000,"moves":true},
 "root":{"kind":"row","gap":12,"pad":[0,14,0,14],"children":[
   {"kind":"text","text":"倒计时","style":"strong"},
   {"kind":"progress","width":"fill","remaining":true}]}}
```

A download (下载进度) can send a new snapshot for each change. Here 420 of 1,000 units have arrived and the clock stays still.

```json
{"height":52,"progress":{"at":420,"of":1000},"edge":true,
 "root":{"kind":"row","gap":8,"pad":[0,12,0,12],"children":[
   {"kind":"text","text":"下载进度 · archive.zip","width":"fill"},
   {"kind":"text","text":"42%","style":"strong"},
   {"kind":"capsule","text":"取消","click":{"press":"cancel"}}]}}
```

**An address** is read by `ft_plugin_core::url::parse`, the one parser in the program (the update module sends its own
requests through it), and must be `https://`, a host name in lower case, no port written, no
user name, no fragment (`#` never goes on the wire and parsers differ on where the host ends before it), and a path
and query of RFC 3986's printable characters only: no `\`, no space, no control character, nothing outside ASCII,
at most 2,048 characters. `Action::Http` carries
the parsed address beside the text so the request goes to the host that was read there. **Redirects are not followed
on their own**: the program sends the request with automatic redirects off, answers the plug-in with the `3xx` it
got, and the plug-in may ask again for the new address, which is checked like any other.

**Headers** a plug-in sets are token names and printable ASCII values, at most 32 of them, and never the ones that
name the host, frame the request or carry the person's cookies (`protocol::BLOCKED_HEADERS`): `Host`,
`Content-Length`, `Transfer-Encoding`, `Connection`, `Keep-Alive`, `Upgrade`, `TE`, `Trailer`, `Expect`, `Cookie`,
`Cookie2`, and any `Proxy-*`; the comparison is without regard to letter case.

**`refused`** is an outcome API 1 answered with for want of a permission. It stays in the types and is not sent any more.
A **fault** is a message the host will not act on at all (a tree over its limits, a bad file name, a non-`https` address, a header outside
printable ASCII, a payload where none belongs or none where one does; `FromPlugin::check`); a plug-in with a fault
is ended, and its panel closes.

**Serialisation: one JSON object per message**, framed by `wire` as a 4-byte little-endian length, the JSON, then
the payload (the rest of the frame). JSON because the manifest and every settings file of the program are JSON
already, so a plug-in author learns one form; because a message is self-describing, so a field added later is
ignored by an older plug-in and defaulted by a newer host, which is what lets `API` stay put; because a message is
small (a panel's tree, an event, a request) and sent when a person does something, so its cost never shows; and
because a frame can be read in a log or a test as it is. Bulk bytes never go inside the JSON: a file, a body, a
picture travel as the frame's payload, raw, so nothing is base64-ed and nothing is copied twice. A binary format
(postcard and the like) would have added a dependency and a schema both sides must hold in step, for a saving that
does not matter at this size. The JSON part is at most 1 MiB; the payload at most 256 MiB, which the host crate may
tighten under its memory limit.

## 4. The interface tree

A plug-in describes a tree of components; `ft-ui` draws it with the program's own components in the person's
theme; the plug-in says nothing about colour, size or font. Each component has an id the plug-in chooses (1 to 64 of
ASCII letters, digits, `.`, `_`, `-`), unique in the tree; a list's rows have ids unique within the list, a row's
buttons ids unique on the row, so events name a path rather than making a plug-in invent a unique id per row button.

| `kind` | Fields | Events |
| --- | --- | --- |
| `column`, `row` | `children` | |
| `text` | `text`, `style` (`body`, `title`, `hint`, or `display` for the one thing the panel is about, such as the word it explains: 32 units, semibold, once in a panel, only to a host whose `hello` said `pastes`, 2026-12-31) | |
| `button` | `label`, `enabled` (default on), `strong` (default off): filled with the accent, for what Enter in the input box does, or for the one of several that is on, which has nothing to do and so is not `enabled` | `clicked { id }` |
| `text_field` | `value`, `placeholder` (one line each), `masked` (default off, left out when off: for a secret such as a service key, the host draws a dot per character and the text cannot be copied or cut out of the field; the plug-in still gets the value in its events) | `changed { id, value }` on each edit; `submitted { id, value }` on Enter |
| `drop_zone` | `label`, `accept` (extensions, lower case, no dot; empty takes any), `multiple`, `slim` (default off: one line high) | `dropped { id, files: [{ file, name, size }] }`, only the accepted files; one file when `multiple` is off |
| `list` | `rows: [{ id, icon?, title, subtitle, right, buttons: [{ id, label }] }]` (up to 1,000 rows, 4 buttons a row) | `row_clicked { list, row }`, `row_button { list, row, button }` |
| `progress` | `value` 0 to 1, or none for a bar that only moves | |
| `slider` | `value`, `min` (default 0), `max` (default 100), `step` (default 1), all whole numbers of 32 bits; `shown` (default off: the number is written at the right, with `unit` after it), `unit` (8 characters, one line), `enabled` (default on), `sounds` (for the volume of something that can be heard, 0 to 100: how much of what the volume lets through it is now, 0 while it is silent; the host moves smoothly from one to the next, so ten trees a second are plenty), `muted` (default off: the volume is kept and can be set, but nothing is heard) | `slid { id, value, done }`: `done` is false while the person drags, true once they let go and for each key |
| `choice` | `label`, `options: [{ id, label }]` (1 to 16), `chosen` (an option's id, or empty), `enabled` (default on), `arrows` (default off: Left and Right in the input box are its while the caret is at the end of the text) | `chosen { id, option }` when another is chosen |
| `select` | `label`, `options: [{ id, label }]` (1 to 200), `chosen` (an option's id, or empty), `placeholder` (what stands there while none is chosen), `enabled` (default on) | `chosen { id, option }` when another is chosen |
| `toggle` | `label`, `on` (default off), `check` (default off: a box with a tick instead of a switch), `enabled` (default on) | `switched { id, on }`: what it is to be |
| `text_area` | `value`, `placeholder`, `lines` (1 to 16 in sight, default 4) | `changed { id, value }` on each edit; `submitted { id, value }` on Ctrl+Enter, on a panel without `actions` |
| `document` | `text` (up to 32,768 characters), formatted as below | `link_clicked { id, link }`: the address |
| `actions` | `actions: [{ id, label, shortcut, enabled, danger }]` (1 to 24; `shortcut` empty or as below, `esc` for one, `enabled` default on, `danger` default off) | `acted { id, action }` |
| `dials` | `dials: [{ id, icon?, rings, title, subtitle, value, unit, level, label, note, lines, buttons, foot, pale }]` (1 to 5): cards about things of which a part is left (below) | `row_button { list, row, button }` for a button, the dial as the row |
| `switches` | `switches: [{ id, title, icon?, on, look, note, value, unit, left, choices: [{ id, label, on }], enabled }]` (1 to 8; the first alone may have `choices`, up to 5, and with them `value` and `unit`), `at` (one's id, or empty), `hint` (one line, default empty): things that are on or off (below) | `row_clicked { list, row }` for a card, `row_button { list, row, button }` for a choice, `chosen { id, option }` for the card an arrow key goes to |
| `rings` | `title`, `value`, `note` (in the middle, one line each), `slices: [{ id, within, share, label, value, hue, rest }]` (up to 600 in all of a tree, in up to 6 rings), `chosen` (a slice's id, or empty), `back`, `busy` (both default off), `list` (the id of a `list`, or empty): what one thing is made of, and those parts again (below) | `slice_clicked { id, slice }`; `clicked { id }` for the middle, with `back` |
| `gallery` | `tiles: [{ id, picture?, label, state }]` (up to 200; `state` is `ready`, `busy` or `failed`), `columns` (1 to 8), `chosen` (a tile's id, or empty) | `tile_clicked { id, tile }` for a press, an arrow key that goes to the tile, and Enter |
| `picture` | `picture` (`{ source: "file", file }` for a dropped file, which the host reads itself, or `{ source: "sent", picture }` for one the plug-in sent), `caption`, `large` (default off: for the picture the panel is about), `spots: [{ id, x, y, width, height, round }]` (up to 32, default none: places on it that are buttons, in parts of its own width and height from its top left corner; `round`, default off, is the ellipse in that box) | `spot_clicked { id, spot }` |
| `icon` | `picture`, as above: a logo or a sign in a row, in its own colours, so the plug-in sends the one for the theme | |
| `chat` | `who`, `faces`, `model`, `groups`, `open`, `waiting`, `turns`, `begins`, `busy`, `taken`: what of the panel is what of a talk (below) | |
| `ticket` | `paper`, `stub`, `torn`, `stopped`, `next`, `kept`, `soon`, `over`: what of the panel is what of a ticket (below) | |
| `divider` | | |
| `window` | `window` (the handle of a window of the plug-in's own process), `height` (units under the input row; with `large` in the manifest it is as high as that), `back` (default off: Esc is the plug-in's), `keys` (default off: every key but Alt+F4 is the plug-in's, and the box takes none), `action` (`{ id, label, enabled, danger }`, default none: one button on the bar under it). The whole tree alone: in another component it is a fault | `key { key, ctrl, alt, shift, win, held }`, `acted { id, action }` for the button |

**A component, once released, stays.** From the first release that has them, components, their fields and their events are
only added to: none is taken away, renamed or made to mean something else, and a field added later has a default that
does what was done before it. So a plug-in goes on working on every later FinalTools without being built again.
`ft-plugin-core/tests/released.jsonl` holds one of each as it is on the wire, and a test reads every line; a line is added to it
for what is new, and none is changed. The other way round, a plug-in made for a later FinalTools than the person has: a
component of a `kind` this one does not know is drawn as a line that says so, a field it does not know is passed over, and
the rest of the panel works.

Limits: 2,000 components (each block of a document counts as one), 16 deep, texts of 4,096 characters (the value of a text
field or a text area 65,536), control characters other than a line break refused everywhere and a line break refused in a
text field. A line break is `\n` alone, both ways. The plug-in replaces the whole
tree on each change: trees are a panel's worth, and a whole tree is simpler on both sides than a diff. The host keeps
the caret and the text a person is typing in a text field or a text area whose `value` did not change between two trees, so a
plug-in that redraws on every keystroke does not fight the person. An icon of a list row is a `picture` source too.

`entered { text }` is of no component: Enter in the input box, with the text there. It also follows the first `input` when
the panel was opened with text after the keyword, so that `关键字 文字` and one Enter can be all it takes. The keywords `?` and
`？` need no space after them: `?文字` is `? 文字`, unless the whole word is a keyword itself. Ctrl+Enter in the input window, with text in it and no panel open, opens the
first plug-in that has one of the two as a keyword and gives it the whole text (less such a mark at its beginning), whatever row
is selected or content attached; the end of the input row says so with the plug-in's name. With no such plug-in Ctrl+Enter
is Enter. A plug-in that has
a button for what is typed does here what the button does; one whose panel does not say what Enter does, does nothing. On a panel with `actions` Enter
is the first action instead, and `entered` comes only at the opening.

**A window of the plug-in's own** is for what the components cannot draw. FinalTools puts it where the panel is and
shows, moves and hides it (`panel.md`, section 5, says what the window has to be like); the plug-in makes it hidden, sends the
tree once it can be seen, and draws. The box stays the person's to type in. `key` says a key pressed there that the box has no
use for, in lower case (`up`, `pagedown`, `enter`, `space`, `f5`, `l`); `ctrl`, `alt`, `shift`, `win` and `held` are left out when off. `held`: the key repeats, which is
told of those that move something alone. A plug-in in a host whose `hello` did not say `hosted` sends no such tree and shows its
window itself. The window never reaches the bar at the bottom, so what must not lie over what it draws can be the `action` there, as where another program's picture fills
it. It is pressed with the pointer alone: a `shortcut` is a fault, for all keys but the host's are the window's. Only a host whose `hello` said `bar`
(`takes_bar()`) draws it; one from before it passes over it and shows the window.

A slider's `min` is under its `max`, its `value` between them and its `step` at least 1; anything else is a fault. The
person can set `min` and each whole count of steps from it (the keys count from where the slider is), and always `max`,
even where no step comes to it. The number follows the pointer without waiting for the plug-in, and a tree that comes while
the person drags does not move the thumb, unless the slider no longer reaches it there, which ends the drag; afterwards it moves when the tree's `value` is another than the tree before said,
like a text field's text. A `slid` that still waits for a busy plug-in gives way to a newer one of the same slider, so a
plug-in that is slow is told fewer numbers, not late ones, and the last is always told, unless the slider meanwhile went,
was disabled or no longer reaches it.

A choice is for a few options the person should see all at once, instead of a button that goes on to the next one. A choice
and a gallery mark what the tree says is chosen and nothing else, so a plug-in that takes the choice answers with a tree
that has it, and one that does not leaves the old one marked. A select and a toggle do the same; a select is for more
options than a choice has room for. An event for an option, a tile, a toggle, an action or a link the newest tree does not
have, or has switched off, is not handed on; nor is one for a spot it does not have.

**Dials** are cards about things of which a part is left, such as an allowance. In a card, from the top: up to two `rings`
(each `{ value, level, mark }`, as a gauge's, the outer one first) around `icon`, a picture source; `title`; `subtitle`; `value` with `unit`,
the one number that counts, in the ring's red at `error`; `label`, what the number is of; `note`; up to 3 `lines`, each
`{ left, right, level }`; up to 2 `buttons`, each `{ id, label, enabled, strong, glow }`; `foot`, in small letters. Every text may be empty and
then takes no room. A line that is too long is cut off, so a plug-in breaks a long one itself. `strong` is for the one
button the card is about, and `glow` says that what it offers is over soon, as on a gauge.
`pale` (default off) draws the rings faint: what is known is old. No ring at all leaves the empty ways. A dial that has the
same `id` in the same component of the next tree turns its rings from the old number to the new one. `halo` on a dial is a gauge's, around its card, and gives the `foot` its colour.
`rest` on the component, up to 24 dials with no buttons, are small cards under the others for those there are too many of: rings, `value` with `unit`,
`title` over that and the first line of `note` beside it, in the halo's colour. A press on one is `row_clicked`, with the component as the list, for the plug-in to say more
about it, as by making it one of the large ones. Only for a host whose `hello` said `stacks`; one from before it shows none of them. `stays` on the component (default off)
is for a tree about one of the dials before it, such as a question: the panel keeps the height it had, and the cards fill it.

**Switches** are things a person turns on and off, such as whether the computer may sleep. Each is a card that is a button as a whole: `icon`
in a circle, `title`, and `note`, how it is now in a few words. `on` gives the circle a colour, and `look` says which: `works`, orange, for something that is
at work; `stops`, red, for something that is kept from working; `plain`, the text's own, for the other of two ways. Of the icon only the shape
counts, which is what is not clear in the picture: the host gives it its colour, so one picture does for light and dark and for on and off. The
first may be set to more than on: then it has `choices` and is large, with a `value` and its `unit`, and `left`, 0 to 100, how much there is still of the time
it is on, as a ring. Like a toggle a switch changes only with the next tree.

The input box keeps the focus, also after a press, and what was typed there goes with one and with the first action, which the plug-in is told as `input`. Its arrows, while nothing is typed there, go from one card to the one that is seen that way, which the plug-in is
told with `chosen`; it answers with that one as `at`, which the host marks. What Enter does is the panel's first action, so the plug-in
gives that the name of what would happen to the marked one. One that knows a switch by what is typed marks it as well, and `hint` is what the
empty box says then, in the placeholder colour: what can be typed. Only to a host whose `hello` said `switches`
(`takes_switches()`): one from before it shows a line in their place, so for that one a plug-in sends toggles.

**Rings** show a whole and its parts, such as what fills a drive. `title`, `value` and `note` stand in the middle and say what the whole is. Each
of the `slices` comes after the one it is in, which `within` names by its place in the list; without it, it is in the first ring. `share` is how
much of the whole way round it takes, of 1,000,000: those in one are together no more than it, and what is left stays empty. They stand in their
order, from the top and clockwise, so a plug-in puts the largest first. `hue`, 0 to 7, is one of the host's colours, best the same for a slice and all that is in it and
another for the next; those further out are paler. `rest` is for many small things
together: grey, and no button. More slices than there may be, one after another that is in it, more in one than there is of it, and a `chosen` or a `list` that is not there are a fault.
While the pointer or the keyboard is on a slice the middle says its `label` and `value`; the plug-in is not told. `chosen` marks one, and in its `list` the row of it. `list` names the list
whose rows are the same things by the same ids: the pointer on one of the two shows the other as well, and on a slice without a row the row of what it is in. `back` makes the middle a button that leads out to what the whole is in, and `busy` says
that it is still being counted.

A slice that has the same `id` in the next tree goes from where it was to where it is. So a plug-in that opens a slice sends the tree of
what is in it with the same ids, and it grows into the whole circle; the tree before it, sent again, is the way back. While it counts it sends a tree now and then, four a
second at most, and they go on from one to the next. An id that is made of the path, or a number kept for it, stays the same; one that counts the slices does not. Only a host whose `hello` said `rings` draws them
(`takes_rings()`); one from before it shows a line in their place, so for that one a plug-in sends the list alone.

`arrows` is for the one choice a person makes again and again as they type, such as whom a question goes to. The first enabled
choice that has it gets the keys, before a slider does. An older FinalTools leaves them to the caret, so such a plug-in has an
action for it too.

A picture's spots are for a control that is a picture, such as a dial or a map. The plug-in draws what is there, and the host
shows only where the pointer and the keyboard are. Where two lie over each other the later one is pressed. An older FinalTools
shows the picture without them, so a plug-in that needs them asks for a FinalTools that has them.

**A talk.** `chat` has nothing of its own to show. It names other components of the tree by their ids, and a panel that is
`large` is then drawn as a talk with one of several (`panel.md`, section 2). Those components are drawn as they are anywhere else and
their events are the same ones; so a plug-in puts it last, and a program before this one shows the panel without it, with one line that says something is for a later one.
At most one in a tree. The parts it names stand in the column itself, not deeper in it, and the rows in the list at the side where there is one. A name of nothing, or of a component of another kind, and one component named twice are a fault.

| Field | |
| --- | --- |
| `who` | The `choice` of whom to ask |
| `faces` | One for each of its options, in their order: `{ option, picture, colours }`. `picture` is a square sign for a light ground; `colours` is `{ ground, lights, edge }`, each colour three numbers from 0 to 255: the ground, four lights that drift on it, four that run around the window while an answer comes. The program makes a ground or a light on which its texts could not be read lighter |
| `model` | The `select` of the model, or empty |
| `groups` | `[{ from, label }]` (up to 32), names over rows of the list at the side, in the rows' order; `from` is the first row under it |
| `open`, `waiting` | The row of the talk that is shown, and those that are being answered. Without a list at the side these two and `groups` are empty |
| `turns` | `[{ question, answer }]`, the oldest first: a `text`, and the ids of what is the answer. `question` is empty for what stands between two turns and nobody asked |
| `begins` | Nothing was asked yet |
| `busy` | The last turn is being answered |
| `taken` | How many questions the plug-in took from the input box since the panel opened. With one more the program empties the box, unless something else was typed there since Enter or the first action was pressed; the plug-in is told of the empty box as of any other text |

**A ticket.** `ticket` is like `chat`: it names other components of the tree's column, and a panel that is `large` is then drawn as a
piece of paper with a stub that is torn off when it is done (`panel.md`, section 2). It is for one thing that is made ready, goes on for a while and is
over, such as files that are sent. Their events are the same ones, a plug-in puts it last, and a program before this one shows the panel without it.
At most one in a tree, not beside a `chat`. The parts it names are children of the tree's `column` itself; a name of nothing, one named twice, and a row that is not there are a fault.

| Field | |
| --- | --- |
| `paper` | What is on the paper, from its top: the first `title` is its large text, alone or as the first of a `row` of texts, which are small beside it, a `list` is names side by side, a `progress` the bars at its foot, with a `hint` just before it over them |
| `stub` | What is on the stub, from its top; from the first `button` on it stands at the bottom. The `strong` button is as wide as the stub, and says Enter while the focus is in the input box: the plug-in does on `entered` what that button does |
| `torn` | It is done: the stub is off. A ticket that is not torn after one that was is a new one |
| `stopped` | Something keeps it from going on: its hints are in the colour of a warning |
| `next` | What is seen of the one after it, or nothing |
| `kept` | The `list` of those before, or empty: each row a small stub, whose buttons are there under the pointer |
| `soon`, `over` | The rows of `kept` that are over soon, and those that are over |

Without anything in `paper` and `stub` the stubs have the panel for themselves. A `drop_zone` is not drawn in such a panel: the whole panel takes
the files, and the ticket has a ring while they are over it. There are no more than about eight names, three lines of settings and one strong button on a ticket; what
is more is cut off, so a plug-in says "还有 29 个" itself.

**Actions.** What can be done on the panel, said once: at most one `actions` in a tree, wherever in it, and it is drawn in
the bar at the bottom of the window, which does not scroll. The first action is the main one: a button, which Ctrl+Enter presses from
anywhere and Enter from the input box. When there are more, all of them are in a menu, which Ctrl+K
opens; one alone is its button and has no menu. So a person who knows one plug-in
knows where to look in the next. A `shortcut` is `ctrl+` or `ctrl+shift+` and a lower-case letter or a digit, and does its
action wherever the focus is; the keys that edit a text (Ctrl+A, C, X, V, Z, Y, Ctrl+Shift+Z), Ctrl+K and Ctrl+M
are refused, and so is one shortcut for two actions. One action may have `esc`: while it is enabled Esc does it, as any other `acted`, in
place of closing the panel, and it stands on the bar with that key where 返回 would be. So a panel that goes into things leads out of them one step at a time;
at the outermost the plug-in leaves the action out or disables it, and Esc closes the panel as ever. It is never the first action, wherever it is
in the list, and not in the menu. A menu or a list that is open, an input method, a confirm step and a window's own `back` have the key before it; ×, Alt+F4 and Backspace in the
empty box still close the panel, and Esc does once the plug-in stopped. Only to a host whose `hello` said `rings` (`takes_rings()`): one from before it refuses the tree. `danger` is for an action that takes something away for good.

**A document's text** is written with a few marks, most of them Markdown's; it is not Markdown, and there is no HTML in it.
- A line that starts with `# `, `## ` or `### ` is a heading, with `- ` an item, with `1. ` (any number) a numbered item, with
  `> ` a quote; two spaces before an item put it one step in, three steps at most. `---` alone is a line across. Three
  backticks, alone or with a word after them, begin and end code.
- Any other line is text. A line break is kept, and an empty line ends the paragraph.
- In a line: `**bold**`, `*slanted*`, `` `code` `` and `[words](https://address)`, stars with no space just inside them. A backslash before a mark makes it a
  plain character, and so does leaving it open to the end of its line: no text is a fault for its marks.

A picture between the texts is a `picture` between two documents. A press on a link tells the plug-in, which opens it, or
does something else, as for any other event; links have no keys yet, so what matters should be an action too.

## 5. The host: `ft-plugin-host`

How the process is started, spoken with and ended is `native.md`, sections 3 and 4. `Host` has no file, network or screen
call of its own: it turns the plug-in's messages into `Action`s the program carries out, and takes the program's answers
back as messages.

| `Host` | |
| --- | --- |
| `start(launch, limits, wake)` | Starts the program; `wake` is called from the host's threads whenever there is something for `next` |
| `open(record)`, `close()` | The panel opens, with what is kept for the plug-in (without a record a `save` is answered `failed`); it closes, and the process goes on |
| `ask(text, from)`, `open_from(answer, record)` | What the plug-in has to say to a text, with or without a panel: gives the question's number, or none where nothing is asked; the panel opens from the answer of that number |
| `input(text)`, `event(event)`, `theme(dark)`, `language(tag)` | What the person typed after the keyword; a component used; the theme; the language of the interface |
| `drop_files(zone, files)` | Files dropped on a drop zone of the last tree: the zone's `accept` and `multiple` are applied here, the files taken are numbered and told |
| `file_read`, `written`, `http`, `saved` | The program's answers, by request number; one to a request that is not open is ignored |
| `next()`, `due()` | The next thing the plug-in did, and when to look though nothing came |
| `quit()`, `end(limit)`, `ender()` | Told to end; ended now; a handle that ends it from another thread and waits for it |
| `at_work()`, `busy()` | Whether it is not done with what it was told; whether it is that or waits for an answer |

| `Action` | The program |
| --- | --- |
| `Ui(tree)` | Draws it |
| `Read { request, file, path }` | Reads the file and answers `file_read` |
| `Write { request, name, bytes, beside }` | Writes next to `beside` or in Downloads, never over a file (section 3), with the mark of the web, and answers `written` |
| `Http { request, method, url, target, headers, body, wait, after }` | Sends it through the system HTTP the update module uses, to `target` (the address as `ft_plugin_core::url::parse` read it), with automatic redirects off, once `after` is over, gives the server `wait` to answer, and answers `http` |
| `Save { request, bytes }` | Keeps them as the plug-in's record, or forgets the record when there are none, and answers `saved` |
| `Picture(id)` | Decodes the bytes `picture(id)` holds and shows them where the tree says |
| `Reveal { path }` | Opens the file's folder with the file selected (`SHOpenFolderAndSelectItems`), never the file itself; it is one the plug-in wrote through `Write` |
| `Paste { text }` | Closes the panel and the input window and pastes the text once where the person was; it stays on the clipboard |
| `Answer { ask, answer }` | Shows it in the plug-in's row, if the text it is about is still there. Only the newest question's comes, and once |
| `Notify { text, level }` | Shows the line |
| `Close` | Closes the panel |

**Limits** (`Limits`, settable by the program), each on what a plug-in could otherwise make *this* program hold or wait for.
What the plug-in uses itself is Windows' to say and the person's to see.

| | Default | Bounds |
| --- | --- | --- |
| `time_to_start` | 30 s | From the start of the program to its `ready` |
| `time_per_message` | 120 s | One message until its `done` |
| `frame_bytes` | 4 B + 1 MiB + 256 MiB | One frame, either way. A payload over it that the program hands the plug-in is told as `too_large` |
| `replies_per_message` | 64 | Answers of the host's own waiting for the plug-in (a request with no panel open, a file that is not there) |
| `picture_bytes` | 32 MiB | Every picture kept for the plug-in, together; 64 pictures at most |

A plug-in past one of them, or with a fault (section 3), is ended with everything it started. None is started again on its
own while it has only a panel; the person summons it again.

## 6. Set aside

- Choosing files through a file dialog: still to come.
