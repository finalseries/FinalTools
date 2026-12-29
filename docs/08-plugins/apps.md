# 08-plugins: apps, reached through one sign-in

State: the program's side is built (sections 2 to 6). No plug-in in the store is an app yet.

The owner's rulings of 2026-12-25: the program gets a page, 应用, on which the person connects a service (Gmail first) and
then uses it from the input window. For now every app on it is reached through Composio, itself on that page: signed in to
once, in the browser, with no key to paste. Password managers and devices at home stay off the page for now.

One thing is proposed and not ruled yet: the page lists only apps a plug-in makes use of (section 4).

A trial plug-in for Gmail with a sign-in of its own has shown that the way works with a real account: signing in, agreeing
to Gmail, a list of mails.

## 1. Shape

An **app** is a plug-in that says which service it uses. There is no second kind of package and no second list to maintain.

| Part | Does |
| --- | --- |
| The program | Signs in to Composio, keeps the key, connects and disconnects services, sends a plug-in's tool calls |
| The plug-in | The panel, and which tool is called with what. It holds no key and sends nothing to Composio itself |
| The store's index | Says which plug-ins are apps, so 应用 needs no other source |

What this gains: one sign-in for every app, one place to see and end connections, one copy of the key instead of one per
plug-in. What it does not: a plug-in is a native program that runs as the person (`native.md`, section 1), so the tool list
below keeps an honest plug-in to what it said and is no fence against another kind.

## 2. `plugin.json`

One optional field, which hosts from before it ignore:

```json
"app": { "service": "gmail", "tools": ["GMAIL_FETCH_EMAILS", "GMAIL_ADD_LABEL_TO_EMAIL"] }
```

- `service`: 1 to 64 of `a-z`, `0-9`, `_`, `-`; Composio's name for it.
- `tools`: 1 to 32 distinct names of `A-Z`, `0-9`, `_`. The session with Composio is opened with these and no others.
- An update that names a tool the installed version did not, or another service, is asked about again, as one that starts to
  run all the time is, and is not made unasked (`auto::update_of`).

The index entry carries the field as it is. The host API stays 2.

## 3. The protocol

| Message | Way | What |
| --- | --- | --- |
| `Open { …, app }` | to the plug-in | `ready`, `apart` (not connected) or `out` (not signed in). Absent from a host from before this: the plug-in says 需要更新 FinalTools and sends none of the following |
| `App { app }` | to the plug-in | The same, when it changes while the plug-in runs |
| `Connect` | from the plug-in | Opens 应用 at this app. Only while handling an `Event`, as `Reveal` |
| `Tool { request, tool }` | from the plug-in | Payload: the arguments, one JSON object. None, another shape, or a name that is no tool's ends the plug-in, as any other fault. Arguments over 1 MiB are answered `too_large`, and a tool the manifest does not name `refused` |
| `Tool { request, outcome }` | to the plug-in | `done` with the tool's JSON as payload; `failed { text }`; `refused`; `apart`; `out`; `unreachable`; `busy` (Composio's limit, or the month's calls are used up); `too_large` |

A tool call counts as one of a plug-in's 8 requests on their way and has the limits of `Http`. A session Composio no longer
knows is opened again once, by the program, and the call repeated only if it never reached the tool.

## 4. The page

应用 stands in 管理中心, in the group 插件, before 我的扩展.

- **The list.** Composio (with its own icon, the one its site gives for a home screen, unchanged: `assets/plugins/composio-180.png.b64`), then the index's entries with `app`, then the installed plug-ins with one that the index does not
  list. A service no plug-in uses is not shown: there would be nothing to open after connecting it. One that is connected
  still, its plug-in gone from here and from the store, has a row under its own name, to be disconnected. Where the store's
  version is of another service than the installed one, the row is the installed one's. A search and kinds of
  apps come when there are enough of them to look through; until then the box over the pages finds 应用 itself.
- **接入** is one press for all that is missing, in this order: install the plug-in, sign in to Composio, agree to the
  service. What is already done is passed over. A step that fails leaves the earlier ones done and says which it was.
- **Before anything is connected**, over the page: what the plug-in does, which steps come, that Composio may ask the service
  for more than the plug-in uses (for Gmail, the whole mailbox), and that what passes through Composio may be kept there for
  up to a year. With a plug-in to install, what stands before every install too.
- **断开** has Composio give up its access to the service, for the person's other computers too. The plug-in stays installed.
  A service whose plug-in was removed can still be disconnected.
- **登出** of Composio disconnects every app first, after a confirm that names them. If Composio cannot be reached, it says
  so and offers to forget the key on this computer only. If Composio knows the key no more, the program is signed out and
  names the services that may still be connected there.

**Choosing a project.** Composio's sign-in page may ask for a project without saying what it is for, and the first person
to try it did not know which to take. While waiting, the page says what to do and not what to consider: 选第一个就好 the first
time, 选「name」，上次用的是它 after that. The name is kept after signing out, and stands beside Composio's 已登录.

## 5. What is kept

One file in the data folder, sealed for the person's Windows account as the account's token is (`sealed.rs`): the key, the
project's name, and for each service the session and the connection. No mail and no other answer
of a tool. The key and the sign-in's secret are never logged. Not part of a backup.

## 6. When it connects

Only on 接入, 断开 and 登出, while a sign-in the person began is waited for (at most ten minutes), and for a plug-in's tool
calls. Showing the page asks Composio nothing; it does fetch the store's index if that was never fetched, as the store's own
page does.

## 7. Pull requests

1. The program, in one: the field, the messages and their checks (`ft-plugin-core`, `ft-plugin-guest`, `ft-plugin-host`,
   `ft-plugin-store`), its side of Composio (`composio.rs`), and the page (`centre/apps.rs`).
2. In the plug-in repository: the vendored copy, `ft-store` writes the field, and the Gmail plug-in drops its own sign-in.
   It is published only then, so nobody has to sign in twice.

## 8. Sources

The owner's ruling of 2026-12-25: the sign-in may follow the trial plug-in's, which was written after reading the source of
Composio's own command line program (<https://github.com/ComposioHQ/composio>, `ts/packages/cli`; the repository is MIT, the
package says ISC). It told which page the person is sent to and how the key is fetched. No code of it is here. This is an
exception to the provenance contract in `AGENTS.md` for this one thing. Everything else is from Composio's public API
description (v3.1) and this repository.

Composio's documentation does not say that other programs may use this sign-in. Its terms and privacy policy (both of
2026-10-17, read 2026-12-25) do not forbid it, and leave two things open that are to be asked of Composio before a release: the
licence covers no "derivative use of the platform", and its home page says to keep a project's key on a server, where this
program keeps it on the person's own computer, sealed. The Fair Usage Policy the terms name was not found. That what passes
through is kept "for up to one year" is from the terms, section 9.
