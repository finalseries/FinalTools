# 08-plugins: every plug-in is a native process (2026-12-23)

State: built (section 8, pull requests 1 to 4). The plug-in repository's part, and with it the release, is still to come.

The owner's ruling of 2026-12-23: plug-ins stop being WebAssembly modules in a sandbox and become native programs, each in
a process of its own. There is **one kind** of plug-in: no isolated level beside a trusted one, and no second runtime.
Safety rests on the store (open source, review, the owner's signature), not on a technical fence.

It replaced the module ABI, the engine, the sandbox and the permissions. The interface tree (`design.md`, section 4), the
panel (`panel.md`) and the store's index, package and install steps (`store.md`) stay, with the changes listed here.

Sources: this repository, measurements of its own plug-ins (section 9), and Microsoft's documentation where named.

## 1. What a plug-in can be

| | Process lives | Who draws | Example |
| --- | --- | --- | --- |
| Panel | From the summon to the panel's close | FinalTools, from the plug-in's tree | TinyImg, AI 生图, volume |
| Own window | Until the plug-in ends itself | The plug-in | A viewer, an editor |
| Background | While FinalTools runs | A panel, its own window, or nothing | Key and mouse counts |

These are not levels of trust: each runs as the person, with everything the person can do. Two manifest fields say which it
is (section 2), and one plug-in may be several, such as a background counter with a panel.

What follows the pointer at the screen's rate (a selection, a brush, a dragged picture) belongs in the plug-in's own window.
A panel is for what changes when the person clicks, types or drops something.

**A panel plug-in still has only the components `ft-ui` draws.** Going native removes the wait for host permissions and
system calls. It does not remove the wait for a new component, such as a slider.

`ft-screenshot.exe` already works this way and stays part of the program, outside the store. Its process handling is what
section 4 reuses.

## 2. `plugin.json`, API 2

| Field | API 1 | API 2 |
| --- | --- | --- |
| `api` | 1 | 2. Nothing else loads |
| `entry` | A `.wasm` file | A `.exe` file, same name rules |
| `permissions` | `files`, `net` | Gone. A manifest or index entry with any name in it is refused, also one with an empty list, so nobody takes it for a limit |
| `panel` | | `true` by default. `false`: choosing the row starts the plug-in and hides the input window |
| `background` | | `false` by default. `true`: kept running with FinalTools, unless the person turns that off |
| `may_stay` | | `false` by default. `true` with `panel` `false`: the person may have it kept running, which it is not until they say so (section 4, 2026-12-30). Nothing for one that has a panel or `background`. A host from before it passes it over |
| `gauges` | | `false` by default. `true`: shows something in the input row while it runs, unless the person turns that off (2026-12-25) |
| `strip` | | `false` by default. `true`: shows a strip over the input window while it runs, on the same terms (2026-12-26) |
| `hosted` | | `false` by default. `true` with `panel` `false`: its window stands in FinalTools' panel, and it is opened and closed as one (2026-12-26) |
| `settings` | | `false` by default. `true`: its own settings are shown in 我的扩展 (section 3, 2026-12-30). A host from before it passes it over |
| `previews` | | `false` by default. `true`: it shows the file that is selected among the results, in a window of its own beside them (section 3, 2026-12-31). A host from before it passes it over |
| `answers` | | Absent by default. `{ attached?, typed? }`: it answers in the result list before it is opened (section 3, 2026-12-31). A host from before it passes it over |

| `account` | | Absent by default. `send`: the plug-in sends files with the person's FinalTools account (section 3, 2026-12-29). A host that does not know the value lends nothing |

| `close_first` | | `false` by default. `true`: an update never ends it. While it runs, the person is asked to close it first (2026-12-30) |
| `memory` | | Absent by default. A whole number from 1 to 1,024: the most memory in MB that the plug-in has in use while it has nothing to do, as the Task Manager shows it, every process it started counted (04-preferences' REQ-462, revised 2027-01-02). Past it 运行状态 says 偏高, past twice that 不健康. Without one, or with anything else there, the limit is 10 MB. A host from before it passes it over |
| `removal` | | Absent by default. A text of 1 to 512 characters: the plug-in's own program is asked before it is removed (`removing` below), and this is what the person is told where it cannot be. While it runs, the person closes it first (2026-12-30) |

A host from before `close_first` and `removal` passes them over: it ends the plug-in for an update and removes it without a word.

The other fields and their rules are unchanged.

**The index keeps format 1.** Old hosts ignore the two new fields, and `check_entry` already lists an entry of another API
without refusing the index. An old FinalTools therefore shows such a plug-in with 需要更新 FinalTools and installs nothing.

`Entry::runnable` must tell the two directions apart. Today every other API reads 需要更新 FinalTools, which would be wrong
for an API 1 entry on a new host. That case becomes 插件尚未更新，暂时无法安装.

## 3. The protocol

**Frames.** Standard input and output, each frame a 4-byte little-endian length and then today's `wire` frame unchanged (JSON
length, JSON, payload). The limits stay: 1 MiB of JSON, 256 MiB of payload. A length over them ends the plug-in before
anything is allocated.

**The plug-in may speak at any time.** Today it can only answer. New trees, notices and requests may now come unasked, which
is what a background plug-in, a timer or a long piece of work on a thread needs.

**`done` keeps the host's order.** After handling a host message the plug-in's SDK sends `done`, and the host sends the next
message only then. Before handling one it sends `taken`: what was sent before that was sent without knowing of the message, so
a tree or a `close` from a thread that had no panel is not taken for the panel that opens just then. So what `PluginLoop` does now stays true: typed text waiting for a busy plug-in is merged, an event made
on a tree that was replaced is dropped, and a plug-in that hangs is noticed. Frames sent unasked may come between, and one that
sends them all the time is still handed what waits for it: after each look at what it sent, a waiting message goes first.

**A text or a drop longer than a frame** is not handed over, and the person is told 内容过长，插件没有收到，请减少后再试. Until
the plug-in has the next text from each field that had one, a click or a drop is not handed over either: it would be done with a text
the person no longer sees. A text submitted meanwhile is handed over as one that changed.

| Host to plug-in, new | |
| --- | --- |
| `hello { api, data_dir, dark, language, gauges, strip, blocks, hosted, stacks, six, settings, moving, previews, rings, answers, pastes, switches, bar, host, stays }` | First message. `data_dir` is a folder of the plug-in's own (section 6). `language`: what the interface is in, as a tag, `zh-CN` or `en` now (2026-12-31); absent from a host from before it. `gauges`: this host takes `gauges`; one from before it says nothing, and the SDK then sends none. `strip`: the same of `strip`. `blocks`: optional support for `strip.layout` (`design.md`, section 3), false when absent. `hosted`: the same of a tree that is a `window`, and of `front`. `stacks`: it shows a gauge's `others` and `halo`, and the `rest` of dials. `six`: it takes six gauges and three rings around an icon, not five and two. `settings`: it shows the plug-in's settings in 我的扩展 (below). `moving`: it plays a picture of the plug-in's own (below). `rings`: it takes `esc` as an action's shortcut and draws the component of that name (`design.md`, section 4). `answers`: it asks the plug-in and shows what it says (below). `pastes`: it takes `paste` and draws a `text` of the style `display` (`design.md`); one from before it would end the plug-in for either. `switches`: it draws the component of that name (`design.md`, section 4). `bar`: it puts the `action` of a `window` on its bar (the same section). `host`: the number of the host's process, the only one the SDK lets come to the front with a `front`. `stays`: whether the plug-in is kept running, only for one with `may_stay`; absent from a host that keeps no such plug-in, and then the SDK sends neither `stay` nor `opened` |
| `strip { act }` | What the person did on the plug-in's strip (`design.md`, section 3) |
| `shown` | The input window came up with the plug-in's gauges in it or its strip over it, after its first frame: the time to see whether they are still right. Told once however often it came up while the plug-in was at work |
| `ask { ask, text, from }` | For one with `answers`: what it has to say to `text` (below). `from` is `attached`, `typed` or `keyword` |
| `theme { dark }` | The person changed the theme |
| `language { language }` | The person changed the language of the interface to this one. What is open and has texts of the plug-in's own, its panel or its settings, it sends again in it. For a language it has no texts in, a plug-in shows its English ones |
| `preview { number, folder }` | For one with `previews`: show this file beside the results. The payload is its full path in UTF-16, low byte first, for a name need not be text. The file before is of no use any more, and one that was not handed over yet is dropped |
| `preview_over` | Nothing is to be seen there any more: what plays is stopped and the file let go of. The window may be kept for the next |
| `stays { on }` | For one with `may_stay`: whether it is kept running from now on. The person said so in 我的扩展, or this answers a `stay`; then it is how it is, which is as before where the choice could not be written down |
| `removing` | The person is about to remove the plug-in, whose manifest has a `removal`. The process was started for this alone, and no panel opens. The plug-in puts up a window of its own on a thread of its own and is `done` with the message; the answer is `removal` |
| `quit` | End now. Follows `close` when the panel was open. A plug-in still at work gets it at once and alone: nothing but `quit` comes before its `done` |

| Plug-in to host, new | |
| --- | --- |
| `ready { api }` | Answer to `hello`. Another number ends it |
| `done` | The last host message is handled. Sent by the SDK |
| `preview { number, window, trouble }` | The window shows something of the file with this number, or there is none and `trouble` says why. The host puts it in its place, sizes and shows it. It is one that is never active (`WS_EX_NOACTIVATE`), since the keys stay the input box's; another is not shown. The window may be of a program the plug-in started, as long as that is in its job. Only to a host whose `hello` said `previews` |
| `answer { ask, answer }` | What the plug-in says to the `ask` of that number, or nothing (below) |
| `stay { on }` | The person turned running in the background on or off in the plug-in's own window. The `stays` after it answers it and all before it: of several in a row only the last counts, and one `stays` may answer them all. A plug-in whose last window closes before that is not told to end until it has it |
| `opened` | A window of the plug-in's is up that no `open` asked for, as after a click on its icon in the taskbar. It is not at rest until its next `close` |
| `removal { go }` | The answer to `removing`, whenever the person gave theirs: whether the plug-in is to be removed. It is the last thing: what was to be deleted is, and the person was told what could not be. The host then sends `quit`. Passed over where nothing was asked |

| Changed | |
| --- | --- |
| `open`, `close` | The panel's opening and closing, no longer the process's. A background plug-in gets many of each |
| `dropped` | Each file also has its `path` |
| `read`, `write`, `http` | Kept as services. No permission is asked, so `refused` is no longer sent. A write still never replaces a file and still carries the mark of the web |
| `save`, `picture`, `notify` | Unchanged. The record stays encrypted for the Windows account |
| `reveal` | Unchanged: once per event, so no plug-in throws windows at the person |
| `connect` | Once per event, as `reveal` (`apps.md`) |
| `paste` | New (2026-12-31). Once per event, as `reveal`: for one event there is one of `reveal`, `connect`, `sign_in` and `paste` (`design.md`, section 3) |

| `pass`, `sign_in` | New, for a plug-in with an `account` in its manifest: below |

A plug-in may do its own file and network work instead of using the services. They remain because they are shorter to use and
because both published plug-ins then need no change to their logic (section 9).

**Negotiating the layout.** With `background` and `strip` in the manifest, check `host.takes_blocks()` before sending
`host.blocks(layout, images)`. Otherwise send the original fields using `host.strip` if `host.takes_strip()` is true.
The SDK skips unsupported sends. Both forms use the same callback and queue. While handling volume or other slider changes,
include a fresh clock position if it moves. Keep the control id when sending an update during a drag.
The host ignores an unknown block kind and rejects an oversized layout as a strip protocol error.

**The person's account** (REQ-451, 2026-12-29). A plug-in with `"account": "send"` can have the site at yohaneowo.com take its files
under the account the person signed in to in FinalTools. It never gets the sign-in, the name or the picture: only a *pass*, which
the site makes for this one use and which ends after an hour at most.

| Message | |
| --- | --- |
| `open { account }`, `account { account }` | How the account stands: `ready`, `ask` (signed in, not allowed to this plug-in yet), `waiting` (the site's page is open in the browser) or `out`. Absent from `open` when the manifest names no use, or this FinalTools knows of none: then the plug-in sends neither of the two below |
| `pass { request }` | Asks for a pass. The answer is `pass { request, outcome }`: `granted { seconds }` with the pass as the frame's payload, or `declined`, `out`, `again` (this sign-in is from before an account could be used for sending: `sign_in` makes a new one), `unavailable`, `unreachable`, `refused` (the manifest names no use) |
| `sign_in` | Opens the site's sign-in in the browser, or its page again while it waits. No answer: `account` says how it goes on |

- **The person is asked once for each plug-in**, by FinalTools and in the place of the plug-in's panel: which plug-in, whose
  account, and what it may do. 不允许 is the default and Enter is it. 允许 takes no press in the first 600 ms, so the second press
  of a double click is no answer. Its ids hold a `/`, which no plug-in's id may, so neither the focus nor a press carries over from the
  plug-in's own buttons. Closing the panel is no answer either; the next `pass` asks again.
- **Only what the person did asks.** A `pass` sent while handling an event may bring up the question and a `sign_in` sent then may open
  the browser, one of either for each event, as `reveal`. Any other `pass` with no leave given is `declined`, any other `sign_in` is passed over.
- **A pass is a credential.** A plug-in keeps it in memory only: not in a file, in its record, in a log or on the panel. It is fetched anew when it is
  about to end. FinalTools holds it only on its way to the plug-in and never writes it to its log.
- **With no panel open** a plug-in with the person's leave still gets passes, so that a file on its way goes on. It is never asked about then.
- **It ends** when the person takes it back on the account's page, signs out, or removes the plug-in; a plug-in installed anew is asked
  about anew. A pass FinalTools has not handed over by then is not given, and the plug-in is told `Declined` or `Out` instead. One
  given before lasts out its time, an hour at most (REQ-451 ④); after a sign-out the site takes it no more once it hears of that,
  which is at once unless there is no connection. A plug-in's folder
  deleted by hand leaves its row on the account's page until it is taken back there or the plug-in is installed again.
- **What it does not do.** As with an app's tools (`apps.md`, section 1), this keeps an honest plug-in to what it said. A plug-in runs as
  the person (section 5), so it is no fence against another kind.

**The settings** (2026-12-30). A plug-in with `"settings": true` in its manifest has its own settings in 管理中心, 我的扩展, on the page
of the plug-in. It says which rows there are; FinalTools draws them, moves between the pages, opens the menus, records the keys and asks
to have a removal confirmed. The model is `ft-plugin-core`'s `settings`, and `examples/plugins/echo/src/settings.rs` has one row of each kind.

| Message | |
| --- | --- |
| `settings_open { session, record }` | The person looks at them. `record` and the payload are as with `open`: the process may have been started for this alone. The answer is `settings` |
| `set { session, id, value }` | The person set row `id`. `value` is `{"on": true}`, `{"chosen": "id"}`, `{"text": "…"}` or `"pressed"`, whole and final. The answer is `settings`, with `trouble { row, text }` when it did not come about |
| `settings_close { session }` | They look at it no more |
| `settings { session, page }`, from the plug-in | Every page, whole, each time. The payload is the pictures of the previews. Also unasked, when something else changed them. One of an earlier `session` is passed over |

- **Beside the panel, not in it.** The settings have an opening of their own, so they never end a panel's work or take its saves: a
  plug-in that starts something at each `open` starts nothing for its settings. There is one process for both. A plug-in that keeps to its panel
  otherwise is started for its settings and ends when both are closed.
- **What comes back is what holds.** A switch turns the moment it is pressed. The page that follows says whether it stayed so.
- **`save`** is answered while the panel or the settings are open, on the same terms.
- **A secret** is told to the plug-in once, when it was typed. The page says from then on only that there is one (`filled`).
- **What a FinalTools does not know** is left out and the page stays whole: a row of a later one says that FinalTools has to be updated for
  it, a preview is not there. A page that breaks a limit ends the plug-in, as a tree does, and the log names the row.

In the SDK that is `Plugin::settings`, which makes the page, and `Plugin::changed`, which does what was set and says in a sentence why it could not be.
`settings_open` comes before the first page, with the record. What takes long goes to a thread; the row says `busy` until that sends
`Remote::settings`. Where `Remote::takes_settings()` is false the plug-in keeps its settings in its panel, and where it is true they are not in both.

```rust
fn settings(&mut self, _host: &mut Host) -> Page {
    Page::new()
        .group(
            Group::new()
                .preview(Preview::gauge(self.gauge(), None))
                .toggle("rings", "在输入栏显示圆环", self.rings)
                .segments("days", "提前几天提醒", &[(1, "1"), (2, "2"), (3, "3")], self.days)
                .enabled(self.rings)
                .note("越接近重置时间，提醒越明显。"),
        )
        .group(Group::new().link("account", "账号", "account", &self.name))
        .page("account", "账号", vec![Group::new().secret("key", "密钥", self.has_key(), "sk-…")])
}

fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
    match (id, value) {
        ("rings", Value::On(on)) => self.rings = on,
        ("days", Value::Chosen(days)) => self.days = days.parse().map_err(|_| "没有这个选项")?,
        ("key", Value::Text(key)) => self.use_key(key)?,
        _ => {}
    }
    self.keep(host);
    Ok(())
}
```

Which row for what, and what the person sees:

| In the SDK | Drawn as | For |
| --- | --- | --- |
| `toggle` | a switch at the end of the row | on or off. The rows it governs follow it with `.enabled(self.on)`: they stay in sight, and cannot be set |
| `segments` | two to five short options in one trough, the chosen one marked | a few that are read at a glance: days, sizes |
| `choice` | what is chosen, with a menu behind it | more options, or longer ones |
| `list` | a line for each option, with a mark | options the person compares. Alone in its group its title stands over the card |
| `styles` | a tile for each, drawn as the option will look | a look. The tile is what the plug-in would show with it: a gauge, a strip, a picture |
| `text`, `secret` | a field | told when the person is done with it: Enter, or by leaving the field, the page or the plug-in. Esc puts it back |
| `hotkey` | its keys, recorded with a press on the row | see below |
| `button`, `danger` | a button; `danger` asks first, in the plug-in's own words | something done now |
| `link` | the row leads to a `page`, one level down | what would make the first page long. `value` says how it stands without going there |
| `info` | a value | something to read |
| `panel` | the row opens the plug-in's panel, with `input` typed | what needs a drawing of its own: the panel may be a `window`, with everything that is on it the plug-in's |

- **A group is a card**: what belongs together, with a title over it and one sentence under it for what the titles do not say. A
  `preview` at the top of the card shows what its rows come to, where it will be: `Preview::gauge` in the input row,
  `Preview::layout` over it, `Preview::picture` by itself. It is drawn by what draws it in earnest, and changes with the page.
- **Hotkeys** are `ctrl`, `alt`, `shift` and `win`, in this order, and a key, joined with `+`: `ctrl+alt+p`. The keys are `a` to `z`, `0` to `9`,
  `f1` to `f24`, `space`, `tab`, `enter`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`, `pagedown`, `up`, `down`, `left` and `right`.
  FinalTools refuses one without Ctrl, Alt or Win, one it has itself and one another row has. That another program
  has it only the plug-in finds out: it says so as the error of `changed`. An empty text means none.
- **They open** once the person has stayed with the plug-in for a fifth of a second. The program's own rows (background, input row, keywords, the
  store, removal) stand under the plug-in's.

**Answers in the result list** (2026-12-31). A plug-in with `answers` in its manifest is asked while the person types, and says in one row what
it knows: a word and what it means. Enter on that row opens its panel. It is for what can be said at once in a line; everything
else is the panel's.

| The text of an `ask` | Asked |
| --- | --- |
| After the plug-in's keyword (`keyword`) | Always, and only that plug-in |
| Brought along: selected or copied before the input window came up (`attached`) | Up to `attached` characters, 2,000 at most |
| Typed without a keyword (`typed`) | With `"typed": "latin"`: 3 to 48 ASCII letters, spaces, `-` and `'`, a letter first. With `"scripts": ["kana", "han"]` (2026-12-31): a text written in one of the writing systems named there. Neither for the writing the interface itself is in (below) |

`scripts` (`ft-plugin-core`'s `script`) has any of `kana`, `hangul`, `cyrillic`, `greek`, `hebrew`, `arabic`, `devanagari`, `thai` and `han`. The text is 2 to 48
characters, or 1 with Han in it where that is named, with a letter of one of them, and beside those nothing but Han, plain letters and digits, spaces, `-`, `'` and `・`, and the marks written on or after its own letters: 食べる, Tシャツ, ラーメン. So a sentence with its
full stop, a file's name or an address is none. A name this host does not know is passed over. One more system is one more line there. It is a field of its own beside
`typed` because a FinalTools from before it passes over a field, but takes a `typed` it does not know as none: a plug-in with both is asked about
English there as it always was.

**What is typed in the writing of the interface's own language is a search, and nobody is asked about it** (2026-12-31). It is most of what the
person types, and it is the names of their programs and files. A text in another writing is one they may not read:

| The interface is in | Never asked about | Asked about, where the manifest names it |
| --- | --- | --- |
| Chinese | Han: 苹果树, and 東京 too | `latin`, `kana`, `hangul` and the others |
| English | Latin letters: `love` | `han`, `kana`, `hangul` and the others |
| Japanese | Kana and Han | `latin`, `hangul` and the others |
| Korean | Hangul | `latin`, `han`, `kana` and the others |

The last two are for when the interface has them: `script` says for each system which languages are written in it, and Latin letters are the own ones of a language
that none names. This is for what is typed alone. After its keyword, and about what was brought along, a plug-in is asked in any writing.

White space at either end does not count and is not handed over. A text longer than 2,000 characters is never asked about.

| `answer` | |
| --- | --- |
| `title` | 1 to 80 characters: what it is about, such as the word |
| `note` | Up to 80, behind the title in the muted colour: how it is said |
| `text` | Up to 200, under it: the answer itself |
| `enter` | Up to 12: what Enter does on that row. Empty is 打开 |
| `offer` | `false` when absent. `true`: no answer yet, but something the plug-in can do with the text. It stands after the answers, and is not shown for a web address or a path that came along: the program does something with those itself |

- **An `ask` is a message like any other**: `taken`, `done`, one at a time. One that waits for a plug-in at work gives way to the next, so it
  is told the newest text alone.
- **Its number** is a higher one each time in the life of the process. At most one answer counts for each, `null` or left out is an answer too
  ("nothing to say"), and one to a number that is not the newest, was not asked or is not with the plug-in yet is passed over. None of
  these ends the plug-in: a thread may be late.
- **An answer off the limits**, without a title or with a control character ends the plug-in, as any message off its limits does. The SDK makes
  each text one line and cuts it, so one that uses it never sends such a one.
- **With no panel open** too: the process may have been started for the question, and has not been told its record. Opened from an answer, it gets
  `open` with that number as `answer`, and the whole text as the first `input`.
- **A plug-in that says nothing** is one with no answer: one made with an SDK from before this passes the question over and is `done` with it.

When the program asks, how long it waits and where the row stands is in `panel.md`, section 5. `examples/plugins/echo` answers `answer <text>` and `offer <text>`.

In the SDK that is `Plugin::ask`, which says that there is nothing unless written, and `Remote::answer`, from there or from a thread. A
FinalTools for which `Remote::takes_answers()` is false never asks. `Remote::paste` does nothing where `Remote::takes_paste()` is false, so what a button
says there is best 复制 or left out.

**A picture of its own that moves** (2026-12-30). For an effect that no other plug-in has, a plug-in sends the frames and FinalTools
plays them. Nothing in them is run. The model is `ft-plugin-core`'s `moving`; `examples/plugins/echo/src/comet.rs` draws one.

| | |
| --- | --- |
| The file | One PNG with the frames side by side, all of one width, on a transparent ground. A second one for the dark theme, or none |
| `frames { count, fps }` | 2 to 60 frames, 1 to 30 in a second. They go by over and over, so the last leads back to the first |
| How large | A frame is at most 256 pixels wide and high, and all of them together 2 million pixels. Around a gauge the file is at most 512 KiB, in a strip or on a settings page it counts with the other pictures |

| Where | In the SDK | Drawn |
| --- | --- | --- |
| Around a gauge | `Remote::moving_gauges` | 48 units wide over the middle of the gauge, so send frames of 96 pixels for a 200 % screen. The rings reach 18 units from the middle: what is to be outside them begins there. It takes the place of the glow or the halo; send the `glow` as well, for its words keep that colour |
| In a strip | `blocks::Kind::Moving` | as large as the block's box lets it be, with nothing cut off |
| On the settings page | `Preview::around`, `Style::around`, `Preview::moving` | as at the first two, or by itself |

- **It stands still** on its first frame where the system does not animate what is inside windows, and under high contrast. There a gauge shows
  its glow's sign instead, if it has one. So the first frame has to say what the whole says.
- **It costs nothing out of sight.** FinalTools draws it only while its window is up and, on the settings page, while it is scrolled into view.
- **What does not fit** (a width the count does not divide, a frame too large, no PNG) is not shown, a gauge has its glow then, and the log says why.
- **A FinalTools from before it** says no `moving`. The SDK sends that one the gauges alone, a strip has nothing in the block's place, and a look is best
  not offered: ask `Remote::takes_moving()`.

**With no panel open**, a plug-in's notices, gauges and strip still pass. A tree or a picture is dropped, and a request is answered at once
with `missing`, `failed` or `unreachable`, as is every request still open when a panel closes. A `pass` is the exception: asked for with no panel open, it is seen to. A background plug-in can
`save` only with its panel or its settings open; what it gathers without one it writes in its own folder. A `reveal` that is not for the
event being handled is passed over, since a thread may be late with one; it no longer stops the plug-in. What was read before
`open` was handed over is not for that panel either.

**The SDK, `ft-plugin-guest`.** `Plugin` and `Host` keep their shape. `ft_plugin_guest::run::<Type>()` is the whole of `main`, in
place of the WebAssembly exports. `Plugin` gains `started` (once, right after `ready`), `shown`, `theme`, `language` and `quit`, which do nothing unless written. A thread reads the input,
so a busy plug-in can ask `Host::quitting()`. `Host::remote()` gives a handle other threads may send through. What the plug-in
prints goes nowhere instead of into the frames. A panic is written to `data_dir/crash.txt`, since standard error goes nowhere.
One that comes out of the plug-in's own functions ends the process, with 101 as its number, whatever is around `run`.
Its words come with the only place where a panic with the same words was seen so far, said as that, caught or not: one may be thrown on
later, or with no panic of its own. Where they were seen at several places none is told, nor for new words after very many different ones.
Where the process ends with it, the last line says so, with the number of the process: the host offers the text with the record of that end and of no other. A panic the plug-in
goes on after, on another thread or caught, leaves another last line, and nothing is written over the text the process ends with, nor does another number take the place of its own.
A message longer than a frame may be ends the process the same way, on any thread: nobody would answer it.

## 4. The process

`shot.rs` already starts a process with two anonymous pipes, only those two handles inherited, a job that ends it with
FinalTools, and a writer thread with a bounded queue. That code moves to `ft-win-common` and both use it.

| | Rule |
| --- | --- |
| Command | The full path of `entry` in the plug-in's folder, no shell, no search, no console window |
| Working folder | The data folder. Never the plug-in's own: a working folder is held open, and the installer could not rename it |
| Job | One per plug-in, `KILL_ON_JOB_CLOSE`, so its own helpers (an `ffmpeg`) end with it and nothing outlives FinalTools |
| Leaving the job | `BREAKAWAY_OK`, so a program the person meant to keep open can be started outside it. The SDK's call for it is `outlive`, which takes the program's other creation flags as well, since a command has one set of them; without it, closing a panel would close that program |
| Foreground | `AllowSetForegroundWindow` for the plug-in's process before `open` and before an event, as for the screenshot process |
| Close | `close` (not to one still at work), then `quit`, then two seconds (today's `CLOSE_GRACE`), then the job is ended |
| Start | No `ready` for 30 seconds: it is ended |
| Hang | No `done` for 120 seconds (today's limit): 插件处理超时，已停止, and it is ended; the panel stays to say so. Closing its panel ends a busy panel plug-in at once, as now |
| Crash | The pipe closes without `quit`: the panel stays to say 插件意外退出, until the person closes it. FinalTools goes on |

Fuel slices, memory and table limits go with the engine. The bounds on what a plug-in can make **the host** hold stay: frame
sizes, pictures, requests on their way, `Books`, and the newest 4096 files written, which are the ones a `reveal` opens. Answers wait for a plug-in that is still at work: they count as requests on
their way until it has them, and their bytes together are no more than one frame's payload. One past that is `failed`, or
`too_large` for a response. Time a plug-in waits because FinalTools has not read what it sent is not counted against it.

**Background plug-ins** start after FinalTools has started and its hotkey works, never before. After a crash one is started again
after 1, 10 and 60 seconds, then left stopped with a notice until the person starts it. Ten minutes of running clears the
count. A summon while it runs starts nothing: the panel opens in the running process. Closing the panel never ends it: at work,
it hears of the close when it is done. Any end but one FinalTools asked for is a crash, whatever the exit code. The crash of one
whose panel is open is said in the panel; its notices with no panel open go to the notice window, with its name.

**One that may stay** (`may_stay`, 2026-12-30) is for a plug-in with windows of its own that is of use without them, once the person wants that. It is
off after installing, whatever the store or an update says, and there is nothing to confirm: the person turns it on, in the plug-in's own
window or with 在后台运行 in 我的扩展, and either shows what the other did. The answer is kept as a background plug-in's is. On, the
plug-in goes on when its last window closes and starts with FinalTools; off, it ends with its last window, or at once when there is none.

- **It ends when the person ends it.** Unlike a background plug-in it may end itself: exit code 0 is a normal end, and it starts again when the person
  opens it or with FinalTools' next start. A crash is no reason to start it again either. That is said only where a window went with it.
- **It has an icon in the taskbar** for as long as it runs with no window, with a way to its window and a way to end it. Where it has to
  be closed first (`close_first`, `removal`), the person is told to look for that icon too.
- **At rest** it holds up no update of FinalTools, which ends it with `quit` and starts it again. A window it brings up by itself is announced with `opened`.

**A plug-in without a panel** (`"panel": false`) gets `open` each time it is chosen, with its record and after
`AllowSetForegroundWindow`; chosen again while it runs, it gets `close` and `open`, and brings its window forward. What was
typed after its keyword follows as one `input`, with no `entered`: `关键字 文字` can be all it takes here too. FinalTools
hides the input window, as for any entry that is started. It may `save` and `notify` as long as it runs. A tree or a picture is
dropped, and `read`, `write` and `http` are answered as with no panel open. It runs until it ends itself: exit code 0 is a
normal end, any other is said in the notice window. `close` from it means that it is done.

**Updating FinalTools.** `Plugins::busy` holds the automatic update off while a panel is open, a plug-in has a request on its way
or is at work, a store step is under way, or a plug-in with windows of its own runs, since the person may have work in one. A
background plug-in at rest does not count; one with windows of its own is at rest until it is opened, and again once it sent
`close`. Before the installer starts, and at 退出, the plug-ins that run without a panel get `quit` and two seconds. If the
installer could not be started, the background ones are started again, but for those the person ended or that were left stopped.

## 5. Installing, and what the person is told

- **Package.** `entry` must begin with `MZ` and be a 64-bit Windows program, whole and laid out to be loaded. The limits stay
  (64 MiB a file, 96 MiB in all). Other files may lie beside it, DLLs among them.
- **Before any change on disk** the process is ended and its exit waited for. `withdraw` stops it today without waiting, which
  was enough while the module was only read into memory. A running program does not stop the folder's rename (tried,
  section 9), so without the wait the old version would run on, unseen, beside the new one. Where the process does not go,
  nothing is changed and the person is told to try again. A rename does fail while the virus
  scanner reads a program just written, so it is tried again for up to two seconds.
- **What the store says.** 插件在沙盒中运行，只能读取你交给它的文件 is no longer true and goes, here and in both READMEs. In its place,
  before 安装: **扩展以你的身份运行，可以访问你的文件、网络和其他程序。请只安装你信任的扩展。** A background plug-in adds: 会在后台持续运行.
- **An update that becomes a background plug-in** asks first, as an update that added permissions did.
- **A folder the store did not put there** is listed with 不是从商店安装 and is not started until the person allows it once.
  Which ones the store made is what `plugins.json` says (`placed`), not the mark in the folder: a folder copied from
  elsewhere brings its mark along. The answer is for the folder the page showed and no other: one that changed since is not
  allowed but shown again. Both `placed` and the answer hold the folder's mark and its place on the disk (volume, file number
  and time of making, which a rename keeps and a copy has not). FAT has no such number, so plug-ins do not run from a data
  folder on it; the one FinalTools makes is on the system's drive, which is never FAT. Marks, manifest and answer are looked at once
  more right before a start, with the program held open so that neither it nor its folder is replaced until it runs. A
  `plugins.json` that cannot be read starts nothing.
- **我的扩展** shows for each running plug-in its private memory and 结束, and for a background one or one that may stay the switch 在后台运行. The memory
  is read every two seconds, and only while the page is open. One ended with 结束 starts again when the person opens it, or with
  FinalTools. Switched off, 在后台运行 ends the plug-in, or lets it go on until its open panel closes; from then on it runs as if
  its manifest did not say `background`. The answer is kept in `plugins.json` (`background`) for that installation, through its
  updates. One made to show something in the input row or over it has the switch 在输入栏显示 too, one for both, kept the same way (`gauges`); it can be
  moved only while 在后台运行 is on. Switched off, what the plug-in sends is kept unseen, so switching it on shows it at once.
- **One with `close_first` or a `removal`** is not ended by the store for an update or a removal: the person closes it, for its removal in either case with a `removal` (`store.md`, section 4). 停用 and 结束 still end it, since that is what they are for.
- **Before the store changes a background plug-in**, it gets `quit` and its two seconds, so that it can write what it gathered;
  a panel one is ended at once.

**What this gives up, plainly.** Any installed plug-in can read what the person can: documents, the clipboard history, and
the records of other plug-ins. AI 生图's record holds an OpenAI key or a ChatGPT sign-in. Its encryption is for the Windows
account, so it does not keep out a program that runs as that account (`panel.md` section 6 says so already).

## 6. A folder for each plug-in

`plugin-data/<id>/` in the data folder, made at the first `hello`: for a database or a cache, which the 8 MiB record is not
for. It is the plug-in's to fill. It is removed with the plug-in, by the rules that remove `plugin-data/<id>.bin`, and only
after the process has ended. Before a removal, the installation it belongs to (its mark and its folder's place) is written to
`plugin-data/<id>.stale`; where that fails, nothing is removed. The note goes with the folder. While it is there, no
other installation is made over it or started before the folder is away, whatever kept it from being moved; and
a removal cut short before it began leaves the plug-in its folder. It is not part of a settings backup.

## 7. Publishing: the program people run is the source that was reviewed

With a sandbox, a package that differed from its reviewed source could do little. Now it could do anything, so the way from
source to package becomes the part that matters.

1. The plug-in repository's CI builds each `.exe` on a GitHub-hosted `windows-latest` machine, from the merged commit, with
   `--locked`. Its rule today allows `ubuntu-latest` only and has to change. Still no machine of our own.
2. CI packs it and writes down the package's SHA-256 and the commit.
3. The owner's script signs an index only when each package's hash is the one CI wrote down.
4. No package built on a developer's machine is released.

Review also covers dependencies: a crate runs with the same rights as the plug-in. New ones are named in the pull request, and
`cargo deny` stays.

**The store's bar**, for the repository's contributing guide:

| | |
| --- | --- |
| Interface | What a panel can show is shown in a panel, not in a window with a framework of its own |
| Background | Only when the function needs it, and at most 10 MB of private memory at rest |
| Behaviour | Ends when told, leaves no process behind, right at every display scale |
| Our own version | FinalTools may decline a plug-in and offer its own, written independently and never from the submitted code |

## 8. Moving over

**No release holds both runtimes.** Two plug-ins are published, both ours.

| Pull request | |
| --- | --- |
| 1. Process code | Out of `shot.rs` into `ft-win-common`. The screenshot process behaves as before |
| 2. The host and the SDK | Frames over pipes, `hello`, `done`, unasked frames, the job, the close; the echo plug-in as a program. Not yet used by the app |
| 3. The switch | API 2, the manifest, the package check, the store's words, folders put there by hand. `wasmi` and the WebAssembly ABI go |
| 4. Background and own windows | `panel`, `background`, restarts, the plug-in's folder, 我的扩展's memory and switches, `busy` |
| Plug-in repository | CI on Windows, TinyImg and AI 生图 at API 2, READMEs |

The release comes after all of them, since API 2 promises all of it. PR 3 takes `wasmi` and the crates only it uses out of
`Cargo.lock`. Nothing is expected to be added.

**On release day**, in this order: the two plug-ins' packages, FinalTools, then at once the new index.

| Person has | Sees |
| --- | --- |
| Old FinalTools, plug-ins installed | They go on working. The store says 需要更新 FinalTools for their new versions |
| New FinalTools, old plug-ins | They do not load. 我的扩展 marks them 需要更新插件 with 更新, not 无法加载. Nothing is fetched until it is pressed |

**Nothing saved is lost on the way.** The start deletes records only of plug-ins whose folder is gone. A folder whose manifest no
longer loads is still listed by `scan`, so its record stays. The update keeps the folder's mark, and with it the record and
the person's keywords. This gets a test of its own: an API 1 folder with a record, a start of the new host, the update, and
the record handed over at `open`.

## 9. Measured

TinyImg and AI 生图 as they are on the plug-in repository's `main`, built as native programs with one line of `main` each and no
change to their code, against the same code under `wasmi`. i7-12700K, Windows 11, Defender on, release builds, 2026-12-23. A
scratch program did it, not kept in the repository. `cargo run -p ft-plugin-host --example process` takes the two times of the
process again, for any plug-in.

| TinyImg | `wasmi` | Native |
| --- | --- | --- |
| `photo.jpg` | 576 ms | 50 ms |
| `screenshot.png` | 3,264 ms | 228 ms |
| `icon.png` | 2,134 ms | 158 ms |
| `gradient.png` | 3,046 ms | 342 ms |
| `photo.webp` | 278 ms | 26 ms |
| Private memory a panel adds | 7.0 MB | 0.7 MB (working set 4.8 MB) |
| One typed character, there and back, median | 0.05 ms | 0.13 ms at 20 ms apart |
| Start to first tree, median / p95 / worst of 50 | 21 / 25 / 27 ms | **44 / 91 / 123 ms** |
| File size | 1.2 MB | 1.9 MB |

**Starting is what gets slower.** The worst was the first start of a new file. The panel shows 正在打开插件… meanwhile, and what is
typed is kept, both as today. If it is felt in use, the process can be started when its row is selected.

Also tried: a plug-in's folder can be renamed while its program runs.

## 10. Tests

- **Model.** API 2 manifests off each rule; a `permissions` with anything in it refused; an index with both APIs read by the old rules and
  the new.
- **Host**, with the echo program: messages split across reads, a length over the limit, a frame unasked in the middle of an
  answer, `done` missing, a crash before `ready`, a crash while a panel is open, a helper process gone with the job, a
  program started outside the job left alone.
- **Store.** Each package refusal; the process gone before the first rename; a hand-made folder not started, nor a copy of one that is allowed, mark and all; the move of section 8.
- **App.** `busy` with a background plug-in idle and at work; restarts and their end; a summon while it runs; panels, crashes,
  the switch, 结束 and the store in an order picked at random, after which no panel waits for ever and no process is left over.
- **By hand**, before release: both plug-ins through their whole use, then an upgrade from 0.6.0 with an OpenAI key saved.

Goals on the machine above: first tree in 100 ms at p95, an idle panel plug-in under 2 MB of private memory, and no plug-in process
left two seconds after its panel closed.

## 11. Settled by the owner, 2026-12-23

- **The first new plug-in is volume.** It needs no background, and from the host only the slider. The rest of the volume
  design (its permission, `watch`, the host's audio thread) belongs in the plug-in. The counter of keys and mouse comes
  second and proves the background.
- **Background plug-ins do not count toward PERF-07's 30 MB.** They are counted apart, each shown in 我的扩展.
- **在后台运行 is on after installing**, since 安装 has just said that it runs in the background.

## 12. Set aside

- Hotkeys of a plug-in's own through FinalTools. It can register one itself; clashes are Windows' to refuse.
- Results of a plug-in in the main list while typing, beyond its one answer (section 3, 2026-12-31).
- A signature by a certificate authority on the `.exe` files. FinalTools itself has none today.
- Other systems than 64-bit Windows.

## 13. Something new to see: which way

Settled with the owner on 2026-12-30. A plug-in that wants to show something takes the first of these that does it.

| | What it takes | Example |
| --- | --- | --- |
| 1. Ready-made parts | nothing of FinalTools: rows, blocks, gauges, the glows | a switch, a list, a strip with a progress bar |
| 2. A moving picture of its own (section 3) | a PNG | a reminder effect of its own around a gauge |
| 3. A new part for all | a change to FinalTools, by the rules below | a colour wheel, a further glow |
| 4. A window of its own (`Kind::Window`, `panel.md`) | the plug-in draws and takes the input itself. The row `panel` of its settings opens it | an editor of lyrics, a graph that is dragged |

A part is added for all plug-ins only so:

1. **Two plug-ins need it**, or one needs it and nothing else does it. What only looks different is a moving picture.
2. **It is named for what it is for**, not for how it looks or whose it is: `segments`, not `pill`; never the name of a plug-in.
3. **What it says is data.** No colour, size or duration that the theme has, no script. Its limits are constants in `ft-plugin-core`, checked there before
   anything is drawn, with a test that goes over each.
4. **It is written down first**, here or in `panel.md` or `design.md`: what it is for, its fields, what the person can do with it, and what an older FinalTools shows.
5. **The echo example has one**, and it was looked at there in the light and the dark theme, under high contrast, with the system's animation off,
   at 100 % and 200 %, and by keyboard alone if it can be used.
6. **A plug-in can ask for it.** `Hello` gets a flag with `#[serde(default)]` and the SDK a `takes_…()`. A FinalTools that does not know it leaves the part out,
   or shows the row with 更新 FinalTools 后才能改这一项, and never ends the plug-in for it. Where the part stands in for an older one, both are sent.
7. **Nothing of it is taken back.** Plug-ins people have are not built again. A new field is optional and means, when it is absent, what was so
   before. A field or a value is never taken out and never comes to mean something else; one that was wrong stays, and a new one is added beside it.
   `crates/ft-plugin-core/tests/released*.jsonl` gets a line for it, and no line there is changed.
