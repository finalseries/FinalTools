# English interface copy

How the English of the interface is written. It follows Apple's [Style Guide][asg] and the [Writing][w], [Buttons][b],
[Menus][m] and [Alerts][a] pages of its Human Interface Guidelines, with the names Windows uses for its own things.
The Chinese is the source of what a text says; the English says the same thing in its own words.

| Kind of text | Form | Example |
| --- | --- | --- |
| Commands, buttons, menu items, page and window titles, names of features | Title-style capitals, a verb first where it acts, no full stop | `Export Backup…`, `Clipboard History` |
| Settings, switches, headings inside a page, descriptions, placeholders, messages | Sentence style | `Search apps on this PC` |
| Whole sentences in messages | A full stop; the last one of a short toast goes without | `Another app is using {}.` |

- A switch names what is on or off (`Use this extension`), not the act (`Turn On`).
- `…` ends a command that asks for more before it acts.
- A feature's name is written the same way in a sentence: `Settings › Quick Setup`, `Do-Not-Summon List`.
- A message says what happened and then what to do. It does not blame, and it does not say *we*, *please* or *sorry*.
- A question that can't be undone says so, and its button names the act (`Delete Permanently`), not *OK*.
- Contractions, with a curly apostrophe: `couldn’t`, `isn’t`. A comma before the last *and* of a list.

| Write | Not |
| --- | --- |
| app | program (but the program of a command line) |
| quit | exit, end, kill |
| turn on, turn off; On, Off | enable, disable |
| choose (a command), select (an item) | the two the other way round |
| display | screen, for a monitor |
| automatically | by itself |
| image | picture |
| extension; Extension in a title | plug-in, plugin, add-on (only the code and the docs for authors say plug-in) |
| launcher, open the launcher | input window, summon |

The names of the actions in the launcher are fixed by `specs/` (REQ-442) and stay as they are there, `Shutdown` and
`Do-Not-Summon List` included. The text of a button or a status line has to fit; tests measure some of them.

[asg]: https://support.apple.com/guide/applestyleguide/welcome/web
[w]: https://developer.apple.com/design/human-interface-guidelines/writing
[b]: https://developer.apple.com/design/human-interface-guidelines/buttons
[m]: https://developer.apple.com/design/human-interface-guidelines/menus
[a]: https://developer.apple.com/design/human-interface-guidelines/alerts
