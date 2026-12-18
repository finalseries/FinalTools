# 08-plugins: plug-ins run in a WebAssembly sandbox (2026-12-18)

The owner's ruling of 2026-12-18, recorded outside the repository: a plug-in has its own interface (typed by keyword
in the input window, shown as a panel under the input row), drawn by FinalTools with fixed GPUI components from the
plug-in's description; a plug-in is Rust compiled to WebAssembly and run in a sandbox, touching only the files the
person hands it and the domains it declares, with its memory measured; the store is a public GitHub repository whose
index the owner signs. This document covers the first pull request: the model crate `ft-plugin-core` (this
skeleton), and the host crate, the sandbox, the example plug-in and the memory measurement that follow in the same
pull request. Drawing and the input window (PR 2), the store and the management centre's page (PR 3) and the first
official plug-in (PR 4) are later documents' matter.

## 1. Shape

| Layer | Crate | State |
| --- | --- | --- |
| Pure logic | `ft-plugin-core`: `plugin.json`, the messages, the interface tree, the frame | This pull request |
| Plug-in side | `ft-plugin-guest`: the module's exports and import around a `Plugin` trait; `examples/plugins/echo`, the example plug-in | This pull request |
| Engine | `ft-plugin-host`: the WebAssembly engine, the sandbox, the limits, the host functions | This pull request |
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

## 6. Still to come in this pull request

- **The engine.** `wasmtime` against `wasmi`, both tried on the example plug-in: the release binary's growth, the
  resident memory added by loading it and handling one message, the first load's time. The choice and the numbers go
  here and in the pull request's description; the owner's concern is memory. Licences within `deny.toml` as it
  stands, from crates.io.
- **The sandbox.** Host functions for exactly the protocol above: the plug-in gets a frame, returns frames; files
  only by id and only with `files: read`, writes only to the host's chosen place with `files: write`, HTTP only to
  the listed hosts through the system HTTP the update module already uses. A memory limit (512 MB to start, settable),
  a fuel or time limit per message, a trap or a fault stops that plug-in alone, and closing the panel drops the
  instance and gives its memory back.
- **The memory measurement**: a release build at rest, with the echo panel open, after it closed; private bytes and
  working set.
