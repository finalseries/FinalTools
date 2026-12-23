# 08-plugins: plug-ins run in a WebAssembly sandbox (2026-12-18)

**Being replaced.** The owner ruled on 2026-12-23 that every plug-in becomes a native process: `native.md`. This document
describes what runs until that is built.

The owner's ruling of 2026-12-18, recorded outside the repository: a plug-in has its own interface (typed by keyword
in the input window, shown as a panel under the input row), drawn by FinalTools with fixed GPUI components from the
plug-in's description; a plug-in is Rust compiled to WebAssembly and run in a sandbox, touching only the files the
person hands it and the domains it declares, with its memory measured; the store is a public GitHub repository whose
index the owner signs. This document covers the first pull request: the model crate `ft-plugin-core`, the ABI and the plug-in side
`ft-plugin-guest`, the host crate `ft-plugin-host` with the engine's choice and the sandbox, the example plug-in and
the memory measurement. Drawing and the input window (PR 2), the store and the management centre's page (PR 3) and the first
official plug-in (PR 4) are later documents' matter.

## 1. Shape

| Layer | Crate | State |
| --- | --- | --- |
| Pure logic | `ft-plugin-core`: `plugin.json`, the messages, the interface tree, the frame | This pull request |
| Plug-in side | `ft-plugin-guest`: the module's exports and import around a `Plugin` trait; `examples/plugins/echo`, the example plug-in | This pull request |
| Engine | `ft-plugin-host`: `wasmi`, the sandbox, the limits, the session that turns messages into actions | This pull request |
| Screens | `ft-ui`: drawing a tree as a panel, events back | PR 2 |
| Services | `ft-launcher-win`: the keyword in the session, file and HTTP requests through the system, the store | PR 2 and 3 |

`ft-plugin-core` depends on `serde` and `serde_json` only, both in the lockfile already. It has no operating-system
call and no engine: everything the engine, the screens and the store agree on is fixed here, and tested here without
either.

| Module | What |
| --- | --- |
| `manifest` | `plugin.json`: its fields, the check every manifest passes, the URL rule the `net` permission is applied with |
| `protocol` | `ToPlugin` (host to plug-in) and `FromPlugin` (plug-in to host), the request, file and picture ids, the check a plug-in's message passes before the host acts |
| `ui` | `Tree`, `Node`, `Kind` (the components), `Event`, and the tree's shape check |
| `wire` | The frame: a length, the JSON message, the payload |
| `version` | `MAJOR.MINOR.PATCH` |

`ft_plugin_core::API` is the host API version, `1`. A manifest names the API it was built against; a plug-in built
against another is refused with the number, before its module is loaded. The number moves only for a change an older
plug-in could not read past (a renamed field, a changed meaning); a new component kind, a new message or a new
optional field does not move it, since an older plug-in never sends the new thing and the host defaults what an
older plug-in leaves out.

## 2. `plugin.json`

One per plug-in, beside its module, in the plug-in's folder under the data folder's `plugins/<id>/` (the store's
pull request fixes the folder). At most 64 KiB.

| Field | Form | Rule |
| --- | --- | --- |
| `api` | number | Must equal `API` |
| `id` | string | 1 to 64 of `a-z`, `0-9` and single `-`, starting with a letter, not ending with `-`, not a Windows device name (below). The folder's name and the key of every record about the plug-in |
| `name` | string | 1 to 64 characters, any script, no control character, no outer white space |
| `version` | string | `MAJOR.MINOR.PATCH`, as `Cargo.toml` writes it; the store orders versions by it |
| `author` | string | As `name` |
| `description` | string, optional | Up to 512 characters, same rules; empty when absent |
| `keywords` | array of strings | 1 to 8 distinct entries of 1 to 32 characters without white space or control characters; any script. Typed in the input window to summon the plug-in; a person can change them on the installed page later (PR 3) |
| `entry` | string | A plain file name ending in `.wasm`: ASCII letters, digits, `.`, `_`, `-`, not starting with `.`, no separator, not a device name, at most 128 bytes. Opened from the plug-in's folder and nowhere else |
| `permissions.files` | array, optional | A set of `"read"` (the files the person dropped on the panel or chose for it) and `"write"` (an output file to a place the person agreed to). Nothing else about files is grantable |
| `permissions.net` | array, optional | Up to 16 distinct host names, lower case, labels of letters, digits and inner hyphens, at least two labels, the last not all digits. A request goes out only to `https://<one of these>` exactly: no sub-domain, no wildcard, no port, no user name; section 3 says what else an address may hold |
| `icon` | string, optional | A plain file name ending in `.png`, same rules as `entry` |

Unknown fields are ignored, so a manifest written for a later host still loads where its known fields pass. A
required field that is not there is `Refusal::Missing` with the field's name; a field outside its rule is the
`Refusal` named for it; a file that is not the JSON object of a manifest at all (bad JSON, a wrong type) is
`Refusal::Json`. The store shows the person the checked `Plugin` (name, version, author, the two permissions) before
anything is installed, and `Session::open` runs the same check on the `Plugin` it is handed before the module is
loaded, so a `Plugin` built or changed by hand is held to the rules too.

**Device names.** Windows treats `CON`, `PRN`, `AUX`, `NUL`, `COM0` to `COM9`, `LPT0` to `LPT9` (and the console's
`CONIN$` and `CONOUT$`) as devices in any folder, in any letter case, with any extension (`nul.png`), with trailing
spaces or dots, and with the superscript digits `¹`, `²`, `³` standing for digits (`COM¹`).
`manifest::is_device_name` knows them all, and no id, entry, icon or output file name (section 3) is one.

## 3. The protocol

The host speaks first and last. Every message the host sends is something that happened; every message the plug-in
sends is a whole new interface or a request. A plug-in reaches nothing except by sending one of these, so the
sandbox's whole surface is this list and the engine's enforcement of it.

| Host to plug-in (`ToPlugin`) | When | Payload |
| --- | --- | --- |
| `open { api, record? }` | The person summoned the plug-in. The plug-in answers with its first tree. `record` says what is kept for it (below): `data { size }`, `empty`, `unreadable`, `failed` | The record (`data`) |
| `input { text }` | What is typed after the keyword, whole, after each change | |
| `event { event }` | A component was used (section 4) | |
| `file { request, outcome }` | Answer to `read`: `data { size }` with the bytes, or `refused`, `missing`, `too_large { size }`, `failed` | The file |
| `written { request, outcome }` | Answer to `write`: `written { file, name }` (the file's number, like a dropped file's, and its name as written), or `refused`, `declined`, `too_large`, `failed` | |
| `http { request, outcome }` | Answer to `http`: `response { status, headers }` with the body, or `refused`, `unreachable`, `too_large` | The body |
| `saved { request, outcome }` | Answer to `save`: `saved`, `too_large`, `failed` | |
| `close` | The panel is closing; the plug-in is unloaded after it | |

| Plug-in to host (`FromPlugin`) | What | Payload |
| --- | --- | --- |
| `ui { tree }` | The whole interface, replacing the one before | |
| `read { request, file }` | Read a file the person handed over | |
| `write { request, name, beside? }` | Write the payload as a file of that name (rules below), next to the dropped file `beside` names, or in the person's Downloads folder | The file |
| `reveal { file }` | 打开所在文件夹: open the folder of a file this plug-in wrote, by the number `written` gave, with the file selected. Only while handling an `event` (something the person did), at most one per host message; outside an event, a second one, a dropped file's number or any other stops the plug-in. No answer | |
| `http { request, method, url, headers, wait?, after? }` | `GET`, `POST` or `PUT` to an `https` address of a listed host (rules below); `wait`, how many seconds the server has for its whole headers and again for each part of the body; `after`, how many the host holds the request first | The body (`GET`: none) |
| `save { request }` | Keep the payload as this plug-in's record, replacing the one before; none forgets it. Only to a host whose `open` carried `record` | The record |
| `picture { picture }` | An encoded image (PNG, JPEG, GIF, BMP, WebP; the host decodes) to show as a `picture` component | The image |
| `notify { text, level }` | One line, up to 256 characters, shown outside the panel | |
| `close` | The plug-in is done; the host closes the panel and unloads it | |

**Requests** carry a number the plug-in chooses (`request`, distinct among its open requests); the answer carries
the same number. **Files** are named by numbers the host issues when files are dropped (the `dropped` event) and
when a `write` is done (`written { file }`), in one series; the plug-in never sees a path, and the host reads the
file itself. A dropped file's number is for `read` and `beside`, a written file's for `reveal` alone (a `read` of it
is `missing`). A file's number is good until the panel closes.
**Pictures** are numbered by the plug-in; sending the same number again replaces the picture.

**An output file's name** (`is_write_name`): letters and digits of any script, spaces inside, `.`, `_`, `-`, `(`
and `)`, 1 to 128 characters, not starting with a dot or a space, not ending with a space or a dot, not a device
name, and not ending in an extension the host never writes whatever the manifest grants: what Windows runs or the
shell follows or what configures a folder or a program. The list is `protocol::BLOCKED_EXTENSIONS`: `exe`, `com`,
`bat`, `cmd`, `ps1`, `psm1`, `psd1`, `ps1xml`, `vbs`, `vbe`, `js`, `jse`, `wsf`, `wsh`, `wsc`, `hta`, `cpl`, `msi`,
`msp`, `mst`, `msc`, `scr`, `pif`, `lnk`, `url`, `dll`, `sys`, `drv`, `ocx`, `inf`, `ini`, `reg`, `application`,
`appref-ms`, `gadget`, `jar`, `vb`, `settingcontent-ms`, `appx`, `msix`, `diagcab`, `chm`, `hlp`, `library-ms`,
`website`, `search-ms`, `searchconnector-ms`, `xll`, and the disk images that open as a drive, `iso`, `img`, `vhd`,
`vhdx`; compared without regard to letter case against what follows the last dot. The host chooses the folder; the plug-in
never names one. **Where a written file goes** (PR 2, the coordinator's ruling of 2026-12-19): into the folder of
the dropped file the plug-in names as `beside`, and when it names none, into the person's Downloads folder (the known
folder `FOLDERID_Downloads`); there is no setting. Nothing is ever written over: the name is created only if it is
free, otherwise `name (1).ext`, `name (2).ext`..., so the dropped file itself is never overwritten. A blocked list is never complete, so every file the host writes for a plug-in also carries the mark
of the web (a `Zone.Identifier` stream with `ZoneId=3`), which puts SmartScreen and Office's protected view in front of
it whatever its extension; the Windows side writes it (PR 2).

**A request's wait** (`wait`, whole seconds, 1 to 300, 15 when left out) is how long the server may be silent, before its
answer and between two pieces of it. It is for a service that works for minutes before its first byte (a picture being
generated). `after` (0 to 300 seconds, none when left out) holds the request before it is sent, for a service that said
to come back later: a plug-in has no timer of its own. A request ends at once when its panel closes, however long it may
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

**An address** is read by `ft_plugin_core::url::parse`, the one parser in the program (the update module sends its own
requests through it), and must be `https://`, a host by the manifest's rules in lower case, no port written, no
user name, no fragment (`#` never goes on the wire and parsers differ on where the host ends before it), and a path
and query of RFC 3986's printable characters only: no `\`, no space, no control character, nothing outside ASCII,
at most 2,048 characters. The host is compared with the manifest's `net` list byte for byte; `Action::Http` carries
the parsed address beside the text so the request goes to the host that was checked. **Redirects are not followed
on their own**: the program sends the request with automatic redirects off, answers the plug-in with the `3xx` it
got, and the plug-in may ask again for the new address, which is checked like any other. A listed host that
resolves to a private or loopback address is the manifest reviewer's concern, not the host's.

**Headers** a plug-in sets are token names and printable ASCII values, at most 32 of them, and never the ones that
name the host, frame the request or carry the person's cookies (`protocol::BLOCKED_HEADERS`): `Host`,
`Content-Length`, `Transfer-Encoding`, `Connection`, `Keep-Alive`, `Upgrade`, `TE`, `Trailer`, `Expect`, `Cookie`,
`Cookie2`, and any `Proxy-*`; the comparison is without regard to letter case.

**Permission refusals are answers, not faults**: a `read` without `files: read`, or an `http` to an unlisted host,
is answered with `refused`, so the plug-in can tell the person why nothing happened. A **fault** is a message the
host will not act on at all (a tree over its limits, a bad file name, a non-`https` address, a header outside
printable ASCII, a payload where none belongs or none where one does; `FromPlugin::check`); a plug-in with a fault
is stopped, as one that traps is.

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

A plug-in describes a tree of components; `ft-ui` draws it (PR 2) with the program's own components in the person's
theme; the plug-in says nothing about colour, size or font. Each component has an id the plug-in chooses (1 to 64 of
ASCII letters, digits, `.`, `_`, `-`), unique in the tree; a list's rows have ids unique within the list, a row's
buttons ids unique on the row, so events name a path rather than making a plug-in invent a unique id per row button.

| `kind` | Fields | Events |
| --- | --- | --- |
| `column`, `row` | `children` | |
| `text` | `text`, `style` (`body`, `title`, `hint`) | |
| `button` | `label`, `enabled` (default on) | `clicked { id }` |
| `text_field` | `value`, `placeholder` (one line each), `masked` (default off, left out when off: for a secret such as a service key, the host draws a dot per character and the text cannot be copied or cut out of the field; the plug-in still gets the value in its events) | `changed { id, value }` on each edit; `submitted { id, value }` on Enter |
| `drop_zone` | `label`, `accept` (extensions, lower case, no dot; empty takes any), `multiple` | `dropped { id, files: [{ file, name, size }] }`, only the accepted files; one file when `multiple` is off |
| `list` | `rows: [{ id, icon?, title, subtitle, right, buttons: [{ id, label }] }]` (up to 1,000 rows, 4 buttons a row) | `row_clicked { list, row }`, `row_button { list, row, button }` |
| `progress` | `value` 0 to 1, or none for a bar that only moves | |
| `picture` | `picture` (`{ source: "file", file }` for a dropped file, which the host reads itself, or `{ source: "sent", picture }` for one the plug-in sent), `caption` | |
| `divider` | | |

Limits: 2,000 components, 16 deep, texts of 4,096 characters (a text field's value 65,536), control characters
other than a line break refused everywhere and a line break refused in a text field. The plug-in replaces the whole
tree on each change: trees are a panel's worth, and a whole tree is simpler on both sides than a diff. The host keeps
the caret and the text a person is typing in a text field whose `value` did not change between two trees, so a
plug-in that redraws on every keystroke does not fight the person. An icon of a list row is a `picture` source too.

## 5. The module ABI

A plug-in is a core WebAssembly module for `wasm32-unknown-unknown`: no WASI, no component model (the engines'
component support would bring more code than the whole of this; a core module with four exports is enough). The
ABI is the frame of section 3 passed through the module's memory:

| The module exports | |
| --- | --- |
| `memory` | Its linear memory |
| `ft_api() -> i32` | The host API it was built against; must equal `API`, checked at load before anything of the module runs: a module with a start function is refused at load, so nothing runs before this |
| `ft_alloc(len: i32) -> i32` | A place for the host's next frame of `len` bytes. Good until `ft_handle` is called; the plug-in owns it again then |
| `ft_handle(ptr: i32, len: i32)` | Handle the frame the host wrote at `ptr` (the place `ft_alloc` gave) |

| The module imports, from the module `finaltools` | |
| --- | --- |
| `ft_send(ptr: i32, len: i32)` | One frame for the host, at `ptr` in the plug-in's memory, read before the call returns; the plug-in may reuse the bytes after |

For each message the host calls `ft_alloc`, writes the frame, calls `ft_handle`. While `ft_handle` runs the plug-in
calls `ft_send` for each frame it answers with, in the order the host is to act on them, and returns; the host
collects the frames during the call, checks each (`wire::from_plugin`, then `FromPlugin::check`) and acts on them
after `ft_handle` returned. Nothing happens between calls: a plug-in has no thread, no timer, no entry but
`ft_handle`, and the host calls it from one thread (the program's thread for that plug-in, not the interface's;
section 7). A trap, a frame the host cannot read, a message that fails the
check, more than the host's number of frames in one call, or `ft_api` not equal to `API`, stops the plug-in: the
panel closes and the instance is dropped.

`ft-plugin-guest` is this ABI from the plug-in's side: a plug-in implements `Plugin::handle(message, payload,
host)` and names its type with `plugin!(Type)`, which writes the three exports around one instance kept in a
thread-local (a module has one thread); `Host::send` is the import. On a target other than `wasm32` the same crate
puts the sent frames in a thread-local outbox, so a plug-in's logic is tested natively with `deliver` and `sent`,
as `examples/plugins/echo` does. The echo plug-in is built with

    cargo build -p ft-plugin-echo --release --target wasm32-unknown-unknown --target-dir target/plugins

which the host crate's tests run themselves (section 6), so no `.wasm` is checked in. The target is installed with
`rustup target add wasm32-unknown-unknown` on each toolchain the gate uses.

## 6. The engine

The plan named two candidates, `wasmi` (an interpreter) and `wasmtime` (a compiler, Cranelift, machine code at
load). For the comparison both were put behind the same `Sandbox` trait in `ft-plugin-host`, each as a cargo
feature, and the same example (`examples/measure.rs`, driven by `scripts/plugin-memory.ps1`) ran over both in a
release build on 2026-12-19: the engine made, the echo plug-in loaded and opened, a 16 MiB file handed over and
hashed by the plug-in (FNV-1a, a few instructions a byte), the session dropped, the engine dropped. Private bytes and
working set are the process's, read from outside at each stop; the baseline is the same example built with no
engine. Both passed `cargo deny` under `deny.toml` as it stands, from crates.io. The numbers are the median of three
runs; the runs agreed within a few hundred KB. The comparison was a one-off: the `wasmtime` module, the feature
switch and the no-engine build were removed once the choice was made, so of the table below only the `wasmi` column
can be run again with the script as it stands (section 7, "Measuring"); the other two columns are the record of that
day's runs.

| | No engine | `wasmi` 2.0.6 | `wasmtime` 51.0.2 (`runtime`, `cranelift`, `std`) |
| --- | --- | --- | --- |
| Crates brought in | | 11 | about 100 |
| Release example, size | 250 KB | 1,862 KB (+1.6 MB) | 12,934 KB (+12.7 MB) |
| Private bytes at start | 1.0 MB | 1.0 MB | 1.0 MB |
| Engine made, echo loaded and opened: private / working set | | 4.4 / 8.4 MB | 6.3 to 8.1 / 12.6 to 21.6 MB |
| The same with a 16 MiB file inside the plug-in | | 19.9 / 24.9 MB | 22.8 to 24.6 / 29.0 to 38.0 MB |
| Session dropped, engine kept | | 2.3 / 7.3 MB | 3.2 to 4.2 / 11.4 to 20.1 MB |
| Engine dropped | | 2.1 / 6.2 MB | 3.2 / 11.2 to 20.1 MB |
| First load and open (compile, instantiate, `Open`) | | 5 ms | 240 ms |
| Hashing 16 MiB inside the plug-in | | 52 to 64 ms | 21 to 22 ms |
| Hashing 64 MiB | | 216 to 264 ms | 87 ms |

**`wasmi` is the engine.** On the three measures the plan asked for it wins each: a tenth of the size, about 2 MB
less private memory with a plug-in open and 1 MB less at rest, and a load fifty times faster, which matters for a
panel that is summoned by a keyword and dropped when it closes. What it gives up is speed inside the plug-in: on the
one workload measured, a byte-at-a-time hash over 16 and 64 MiB, two and a half times slower than machine code.
That is the measured fact; how a real plug-in's work compares (an image codec is not a hash loop) is for that
plug-in's pull request to measure. Long work is not cut off for being long: fuel only slices a call so the host can
look at it, and the bound is the time limit per message (section 7). The first such measure: TinyImg (the plug-in
repository's head `52c144f`, release wasm, release host, default limits, 2026-12-19) compressing its test images
took 3.2 s for `gradient.png` (282 KB to 123 KB), 3.3 s for `screenshot.png` (88 KB to 23 KB) and 2.1 s for
`icon.png` (25 KB to 12 KB), the time of the one `file_read` call that hands the image over, two runs each agreeing
within 0.1 s; under the earlier fixed allowance of 4,000,000,000 fuel per message, TinyImg's review found such
images trapping for fuel. Should a
plug-in ever need Cranelift's speed, the trait is where it would go back in.

The file's bytes are in the plug-in's memory once: the program's buffer is moved into the frame, the frame is written
into the module's memory, and both host copies are dropped before the call returns, which is why the 16 MiB file
adds 15.5 MB and not 32 or 48. Dropping the session gives the module's memory back at once (phase 3), on both
engines; what stays above the start is the allocator's retention, not the engine's.

The debug build of `wasmi` needs its `auto-dispatch` feature: optimised, the interpreter dispatches by tail calls;
unoptimised, LLVM does not make them sibling calls and the interpreter would recurse once per instruction and
overflow a test thread's stack, so the feature switches debug builds to a loop. The host crate's tests run in debug.

## 7. The host: `ft-plugin-host`

The engine is behind a small trait (`engine::Sandbox`: `api`, `handle` a frame and give back the frames sent,
`memory_bytes`); for the measurement above each candidate was a module of the same shape behind a cargo feature, and
only `wasmi`'s is kept. Around it, `Session` is the sandbox's policy and the
message loop, with no file, network or screen call of its own: it turns the plug-in's messages into `Action`s the
program carries out and takes the program's answers back as messages, so all of it is tested in memory.

| `Session` | |
| --- | --- |
| `open(engine, plugin, wasm, limits)` | Checks the manifest again (`Fault::Manifest`), loads the module under it, checks the exports and `ft_api`, sends `Open`; the actions are the first tree |
| `open_with(engine, plugin, wasm, limits, stop)` | The same under a `Stop` the program already holds, so `ft_api` and `Open` can be ended too (`Fault::Trap(Trap::Cancelled)`) |
| `open_with_record(..., record)` | The same from a program that keeps records: `Open` carries what is kept, and a `save` comes back as an action (without it, or when the record could not be read, the session answers `failed`) |
| `stop_handle()` | A clone of the session's `Stop`, for the interface thread |
| `input(text)`, `event(event)` | What the person typed after the keyword; a component used |
| `drop_files(zone, files)` | Files dropped on a drop zone of the last tree: the zone's `accept` and `multiple` are applied here, the files taken are numbered, the paths kept in the session, and the `dropped` event sent with the numbers |
| `file_read`, `written`, `http`, `saved` | The program's answers, by request number; an answer to a request that is not open is ignored; a payload over the limit becomes `too_large`. `written` takes the path of the file as written (the session numbers it and tells the plug-in the number and the name) or the outcome that says why not |
| `close()` | `Close` to the plug-in; the session is closed whatever it answers, and the program drops it, which drops the instance and its memory |
| `tree()`, `picture(id)`, `file(id)`, `memory_bytes()` | What the drawing side needs |

| `Action` | The program |
| --- | --- |
| `Ui(tree)` | Draws it |
| `Read { request, file, path }` | Reads the file and answers `file_read` |
| `Write { request, name, bytes, beside }` | Writes next to `beside` or in Downloads, never over a file (section 3), with the mark of the web, and answers `written` |
| `Http { request, method, url, target, headers, body, wait, after }` | Sends it through the system HTTP the update module uses, to `target` (the address as `ft_plugin_core::url::parse` read it, its host already passed against the manifest's `net`), with automatic redirects off, once `after` is over, gives the server `wait` to answer, and answers `http` |
| `Save { request, bytes }` | Keeps them as the plug-in's record, or forgets the record when there are none, and answers `saved` |
| `Picture(id)` | Decodes the bytes `picture(id)` holds and shows them where the tree says |
| `Reveal { path }` | Opens the file's folder with the file selected (`SHOpenFolderAndSelectItems`, or `explorer /select,`), never the file itself (no `ShellExecute` on it); the file is one the plug-in wrote through `Write`, and the session lets at most one through per program call, only in answer to an event |
| `Notify { text, level }` | Shows the line |
| `Close` | Closes the panel and drops the session |

Inside the loop, a `read` without `files: read`, a `write` without `files: write` and an `http` to a host the
manifest does not list are answered `refused` by the session itself, in the same call, before the actions are
returned; a `read` of an unknown number is `missing`. Each such answer is one more `ft_handle` call inside the same
loop, so the loop is bounded in two ways: at most `replies_per_message` answers of the session's own per program
call (a plug-in that meets each refusal with another request is stopped at the 65th, not fed for ever), and at most
`bytes_per_message` bytes out of the plug-in per program call, summed over every `ft_handle` call the loop made.
While the panel is closing (`close()`), only the plug-in's own `Close` is heard: a tree, a request or a picture sent
then is dropped, not acted on. A fault (`Fault`: a trap, a frame that cannot be read, a message that fails its
check, a request number still open used again, a `reveal` of a file the plug-in did not write or outside an event or
a second in one call, too many or too
large pictures, too many replies, too many bytes) stops the session: the call returns the fault, every later call
returns `Stopped`, and the program drops the session and the panel. No plug-in is restarted on its own; the person
summons it again.

**Threads, fuel and time.** A `Session` is `Send`: the program runs each plug-in on a thread of its own and keeps the
`Stop` from `stop_handle()` on the interface thread, so a plug-in at work never holds up drawing or typing. Every
call into the module runs in slices of `fuel_per_slice` (wasmi's resumable calls: a slice that runs out pauses the
call where it was). Between two slices the host checks the `Stop` and the message's time; if neither says stop, the
call gets another slice and goes on, so the plug-in does nothing for it and long work is never cut off by fuel. The
time is counted from the start of the program call (`open`, `input`, `file_read`...) and covers every call into the
module that program call makes: for `open`, `ft_api` and `Open` together; for the others, the session's own answers
inside it. Past `time_per_message` the call ends with `Fault::Trap(Trap::Time)`, and after `stop()` with
`Fault::Trap(Trap::Cancelled)`, each at the end of the slice running then (or before the first, if the `Stop` was
already used), and the session is stopped like after any trap; `open` reports these the same way, never as a load
error. The
panel closing while its plug-in is busy is `stop()` and then dropping the session; the person cancelling a long piece
of work is the same, and the plug-in is summoned again. In a release build a slice of the default 100,000,000 is a
few hundredths of a second: a spin under a one-second limit ended 3 to 70 ms after it (2026-12-19), and a loop of a
billion rounds (some 5,000,000,000 fuel) finished in 5 s.

**Limits** (`Limits`, settable by the program), each on something a plug-in could otherwise make the host spend
without end:

| | Default | Bounds |
| --- | --- | --- |
| `wasm_bytes` | 32 MiB | The module itself: a larger one is not compiled (`LoadError::TooLarge`). Compiling is the host's own work, which no fuel slice or time limit reaches, so it is bounded by size, and it is not started for a plug-in whose `Stop` is already used. (wasmi's `EnforcedLimits` on the module's shape are left for the store's install check, PR 3.) |
| `memory_bytes` | 512 MB | The module's linear memory; a growth past it traps |
| `table_elements` | 10,000 | The module's function table; a `table.grow` past it traps (a table is not memory, and each element costs the host a pointer) |
| `fuel_per_slice` | 100,000,000 | Not a bound but a rhythm: how much a call runs (about one unit per instruction) before the host looks at its `Stop` and its time, and gives it the next slice |
| `time_per_message` | 120 s | One program call: `open` (`ft_api` and `Open` together), or any other with the session's own answers in it; past it `Trap::Time` |
| `frames_per_message` | 64 | Frames one `ft_handle` call may send |
| `frame_bytes` | 4 B + 1 MiB + 256 MiB | One frame, either way |
| `bytes_per_message` | 4 B + 1 MiB + 256 MiB | All frames of one `ft_handle` call together, checked on the length before a byte is copied out of the module; and all frames of one program call together, across the session's own answers |
| `replies_per_message` | 64 | Answers of the session's own (`refused`, `missing`) in one program call |
| `picture_bytes` | 32 MiB | Every picture the session keeps for the plug-in, together; 64 pictures at most |

The engine's limiter is wasmi's `StoreLimits` on the one memory, one table and one instance a module may have, with
`trap_on_grow_failure`; a start function is not allowed (`allow_start_fn(false)`), so the first code of the module
to run is its `ft_api`. The frame limit also bounds what the program hands the plug-in (a file, a body): over it,
the plug-in is told `too_large` instead.

**Tests.** `ft-plugin-host`'s `tests/echo.rs` builds the echo plug-in for `wasm32-unknown-unknown` (into
`target/plugins`, its own target directory, so the test's own cargo lock is not in the way) and runs it on every
engine compiled in: the panel opens, typed text is echoed, two dropped files are asked to be read and shown with
their sizes, a read answered with bytes shows the count and the hash, a `missing` answer gives a notice, a row
button removes a row and 清空 empties the list, `Close` closes; the drop zone's filter and an unknown zone; the
refusals (no `files: read`, no `files: write`, a host not listed) answered by the session and the same requests
granted under a manifest that allows them, with the write's `beside` path; a picture kept; a trap, a bad tree, a
flood of frames, a repeated request each stopping the plug-in; a spin stopped by the time limit and a growth stopped by the
memory limit, both followed by `Stopped`; a module that is not WebAssembly and the empty module refused at load;
a 4 MiB file handed over whole and `too_large` when the frame limit is lower. `tests/sandbox.rs` is the security
review's findings as regression tests: the refusal loop stopped by the reply budget (with `files: read` missing,
with a missing file, with an unlisted host, and while closing), the per-call byte budget over 64 pictures of 1 MiB
from an 8 MiB plug-in and the same budget summed across a program call, the pictures' byte budget and count, the
manifest checked again at `open`, only `Close` heard while closing, `reveal` of a written file and of anything else
(and a written file's number not readable), `reveal` only in answer to a click and once per click, a module over
`wasm_bytes` and a stopped plug-in not compiled, and, with modules written byte by byte in the test (the echo plug-in
cannot be these), a start function refused before it runs, a `table.grow` of forty million elements stopped by the
table limit, the limit holding across calls, and a table declared past it refused at load. The checks of names,
headers and addresses (device names, blocked extensions, blocked headers, the address forms of the review) are unit
tests of `ft-plugin-core`. Long work has its own three: two million rounds of a hash in slices of a hundred
thousand fuel units finishing, a spin ended by the time limit, and the echo plug-in spinning on a thread of its own
while the test's main thread goes on, then ended by `Stop` from that thread; and starting has three: a `Stop` used
before `open` and one used while a module's `ft_api` spins, both `Fault::Trap(Trap::Cancelled)`, and a spin in
`ft_api` or in `Open` ended by the time limit. The echo plug-in's own logic and the guest glue have native tests too.

**Measuring.** `cargo build --release -p ft-plugin-host --example measure`, then
`scripts/plugin-memory.ps1 -Exe target/release/examples/measure.exe -MiB 16`: the script starts the example, which
stops between phases, and reads its private bytes and working set at each; this reproduces the `wasmi` column of
section 6 (the `wasmtime` and no-engine columns were the one-off comparison of section 6 and cannot be run again from
this tree). The program itself does not show a panel yet (PR 2), so the three points of the plan (no plug-in, the
echo panel open, the panel closed) are the example's phases 0, 2 and 3 of a release build of the host; the same
script will run against the program once PR 2 lands.

## 8. Set aside

- Drawing the tree and the panel under the input row, the keyword in the session, the file actions on Windows: PR 2
  (`panel.md`), and the HTTP action through the update module's WinHTTP (`panel.md`, section 6). The file dialogs:
  still to come.
- The store, installation into the data folder, the installed page, changing a plug-in's keywords: PR 3.
- A plug-in kept loaded between summons, or running in the background: the ruling is one instance per panel, dropped
  when the panel closes.
- The component model and WASI: not needed by the ABI; a plug-in links no system interface.
