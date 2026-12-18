# 08-plugins: plug-ins run in a WebAssembly sandbox (2026-12-18)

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
| `id` | string | 1 to 64 of `a-z`, `0-9` and single `-`, starting with a letter, not ending with `-`. The folder's name and the key of every record about the plug-in |
| `name` | string | 1 to 64 characters, any script, no control character, no outer white space |
| `version` | string | `MAJOR.MINOR.PATCH`, as `Cargo.toml` writes it; the store orders versions by it |
| `author` | string | As `name` |
| `description` | string, optional | Up to 512 characters, same rules; empty when absent |
| `keywords` | array of strings | 1 to 8 distinct entries of 1 to 32 characters without white space or control characters; any script. Typed in the input window to summon the plug-in; a person can change them on the installed page later (PR 3) |
| `entry` | string | A plain file name ending in `.wasm`: ASCII letters, digits, `.`, `_`, `-`, not starting with `.`, no separator, at most 128 bytes. Opened from the plug-in's folder and nowhere else |
| `permissions.files` | array, optional | A set of `"read"` (the files the person dropped on the panel or chose for it) and `"write"` (an output file to a place the person agreed to). Nothing else about files is grantable |
| `permissions.net` | array, optional | Up to 16 distinct host names, lower case, labels of letters, digits and inner hyphens, at least two labels, the last not all digits. A request goes out only to `https://<one of these>` exactly: no sub-domain, no wildcard, no port, no user name |
| `icon` | string, optional | A plain file name ending in `.png`, same rules as `entry` |

Unknown fields are ignored, so a manifest written for a later host still loads where its known fields pass. A
missing required field, a wrong type or anything outside the rules is one `Refusal` naming the field; the store shows
the person the checked `Plugin` (name, version, author, the two permissions) before anything is installed, and the
host checks the manifest again before each load.

## 3. The protocol

The host speaks first and last. Every message the host sends is something that happened; every message the plug-in
sends is a whole new interface or a request. A plug-in reaches nothing except by sending one of these, so the
sandbox's whole surface is this list and the engine's enforcement of it.

| Host to plug-in (`ToPlugin`) | When | Payload |
| --- | --- | --- |
| `open { api }` | The person summoned the plug-in. The plug-in answers with its first tree | |
| `input { text }` | What is typed after the keyword, whole, after each change | |
| `event { event }` | A component was used (section 4) | |
| `file { request, outcome }` | Answer to `read`: `data { size }` with the bytes, or `refused`, `missing`, `too_large { size }`, `failed` | The file |
| `written { request, outcome }` | Answer to `write`: `written { name }`, or `refused`, `declined`, `too_large`, `failed` | |
| `http { request, outcome }` | Answer to `http`: `response { status, headers }` with the body, or `refused`, `unreachable`, `too_large` | The body |
| `close` | The panel is closing; the plug-in is unloaded after it | |

| Plug-in to host (`FromPlugin`) | What | Payload |
| --- | --- | --- |
| `ui { tree }` | The whole interface, replacing the one before | |
| `read { request, file }` | Read a file the person handed over | |
| `write { request, name, beside? }` | Write the payload as a file of that name where the person agreed (next to `beside` when the person's setting says so) | The file |
| `http { request, method, url, headers }` | `GET`, `POST` or `PUT` to an `https` address of a listed host | The body (`GET`: none) |
| `picture { picture }` | An encoded image (PNG, JPEG, GIF, BMP, WebP; the host decodes) to show as a `picture` component | The image |
| `notify { text, level }` | One line, up to 256 characters, shown outside the panel | |
| `close` | The plug-in is done; the host closes the panel and unloads it | |

**Requests** carry a number the plug-in chooses (`request`, distinct among its open requests); the answer carries
the same number. **Files** are named by numbers the host issues when files are dropped (the `dropped` event); the
plug-in never sees a path, and the host reads the file itself. A dropped file's id is good until the panel closes.
**Pictures** are numbered by the plug-in; sending the same number again replaces the picture.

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
| `text_field` | `value`, `placeholder` (one line each) | `changed { id, value }` on each edit; `submitted { id, value }` on Enter |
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
| `ft_api() -> i32` | The host API it was built against; must equal `API`, checked at load before anything runs |
| `ft_alloc(len: i32) -> i32` | A place for the host's next frame of `len` bytes. Good until `ft_handle` is called; the plug-in owns it again then |
| `ft_handle(ptr: i32, len: i32)` | Handle the frame the host wrote at `ptr` (the place `ft_alloc` gave) |

| The module imports, from the module `finaltools` | |
| --- | --- |
| `ft_send(ptr: i32, len: i32)` | One frame for the host, at `ptr` in the plug-in's memory, read before the call returns; the plug-in may reuse the bytes after |

For each message the host calls `ft_alloc`, writes the frame, calls `ft_handle`. While `ft_handle` runs the plug-in
calls `ft_send` for each frame it answers with, in the order the host is to act on them, and returns; the host
collects the frames during the call, checks each (`wire::from_plugin`, then `FromPlugin::check`) and acts on them
after `ft_handle` returned. Nothing happens between calls: a plug-in has no thread, no timer, no entry but
`ft_handle`, and the host calls it from one thread. A trap, a frame the host cannot read, a message that fails the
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
load). Both were put behind the same `Sandbox` trait in `ft-plugin-host`, each as a cargo feature, and the same
example (`examples/measure.rs`, driven by `scripts/plugin-memory.ps1`) ran over both in a release build on
2026-12-19: the engine made, the echo plug-in loaded and opened, a 16 MiB file handed over and hashed by the plug-in
(FNV-1a, a few instructions a byte), the session dropped, the engine dropped. Private bytes and working set are the
process's, read from outside at each stop; the baseline is the same example built with no engine. Both passed
`cargo deny` under `deny.toml` as it stands, from crates.io. The numbers are the median of three runs; the runs
agreed within a few hundred KB.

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
panel that is summoned by a keyword and dropped when it closes. What it gives up is speed inside the plug-in, two
and a half times slower than machine code on a tight loop; for the plug-ins planned (a panel that lists, converts,
hashes, talks to a service, and the first official one that compresses images) the work is a fraction of a second
either way, and the fuel limit is per message and settable if a plug-in turns out to need more. Should a plug-in
ever need Cranelift's speed, the trait is where it would go back in; the measurement says not now.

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
| `open(engine, plugin, wasm, limits)` | Loads the module under the manifest, checks the exports and `ft_api`, sends `Open`; the actions are the first tree |
| `input(text)`, `event(event)` | What the person typed after the keyword; a component used |
| `drop_files(zone, files)` | Files dropped on a drop zone of the last tree: the zone's `accept` and `multiple` are applied here, the files taken are numbered, the paths kept in the session, and the `dropped` event sent with the numbers |
| `file_read`, `written`, `http` | The program's answers, by request number; an answer to a request that is not open is ignored; a payload over the limit becomes `too_large` |
| `close()` | `Close` to the plug-in; the session is closed whatever it answers, and the program drops it, which drops the instance and its memory |
| `tree()`, `picture(id)`, `file(id)`, `memory_bytes()` | What the drawing side needs |

| `Action` | The program |
| --- | --- |
| `Ui(tree)` | Draws it |
| `Read { request, file, path }` | Reads the file and answers `file_read` |
| `Write { request, name, bytes, beside }` | Writes where the person agreed and answers `written` |
| `Http { request, method, url, headers, body }` | Sends it through the system HTTP the update module uses and answers `http`; the address already passed the manifest's `net` |
| `Picture(id)` | Decodes the bytes `picture(id)` holds and shows them where the tree says |
| `Notify { text, level }` | Shows the line |
| `Close` | Closes the panel and drops the session |

Inside the loop, a `read` without `files: read`, a `write` without `files: write` and an `http` to a host the
manifest does not list are answered `refused` by the session itself, in the same call, before the actions are
returned; a `read` of an unknown number is `missing`. A fault (`Fault`: a trap, a frame that cannot be read, a
message that fails its check, a request number still open used again, more than 64 pictures) stops the session: the
call returns the fault, every later call returns `Stopped`, and the program drops the session and the panel. No
plug-in is restarted on its own; the person summons it again.

**Limits** (`Limits`, settable by the program): memory 512 MB (a growth past it traps), fuel 4,000,000,000 per
`ft_handle` call (about one unit per instruction: the `!spin` test runs out of 5,000,000 in about a second in the debug interpreter),
64 frames per call, and a frame of at most the JSON limit and the payload limit of `wire`, which also bounds what
the program hands the plug-in. The engine's memory limiter is wasmi's `StoreLimits` on the one memory, one table,
one instance a module may have; fuel is set again before every call, so a message gets the whole allowance.

**Tests.** `ft-plugin-host`'s `tests/echo.rs` builds the echo plug-in for `wasm32-unknown-unknown` (into
`target/plugins`, its own target directory, so the test's own cargo lock is not in the way) and runs it on every
engine compiled in: the panel opens, typed text is echoed, two dropped files are asked to be read and shown with
their sizes, a read answered with bytes shows the count and the hash, a `missing` answer gives a notice, a row
button removes a row and 清空 empties the list, `Close` closes; the drop zone's filter and an unknown zone; the
refusals (no `files: read`, no `files: write`, a host not listed) answered by the session and the same requests
granted under a manifest that allows them, with the write's `beside` path; a picture kept; a trap, a bad tree, a
flood of frames, a repeated request each stopping the plug-in; a spin stopped by fuel and a growth stopped by the
memory limit, both followed by `Stopped`; a module that is not WebAssembly and the empty module refused at load;
a 4 MiB file handed over whole and `too_large` when the frame limit is lower. The echo plug-in's own logic and the
guest glue have native tests too.

**Measuring.** `cargo build --release -p ft-plugin-host --example measure`, then
`scripts\plugin-memory.ps1 -Exe target
elease\examples\measure.exe -Engine wasmi -MiB 16`: the script starts the
example, which stops between phases, and reads its private bytes and working set at each; the engine's name is the
feature's, and `--no-default-features` builds the example without an engine for the program size's baseline.

## 8. Set aside

- Drawing the tree and the panel under the input row, the keyword in the session, the file dialogs, the HTTP and
  file actions on Windows: PR 2.
- The store, installation into the data folder, the installed page, changing a plug-in's keywords: PR 3.
- A plug-in's settings of its own (an API key for a cloud service): the first official plug-in's pull request says
  how; the manifest has no field for it yet.
- A plug-in kept loaded between summons, or running in the background: the ruling is one instance per panel, dropped
  when the panel closes.
- The component model and WASI: not needed by the ABI; a plug-in links no system interface.
