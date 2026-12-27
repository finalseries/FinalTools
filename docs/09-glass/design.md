# 09-glass: the look of the windows (2026-12-23)

The owner's request: a complete interface in the manner of liquid glass. This document says what the look is, what
it may never cost, and where each part lives. It changes how the windows are drawn, not what they do: no size the
hosts place windows by, no key, no event and no setting changed. One size inside a
window did: the history preview's info line, and with it the room a picture is fitted to.

## 1. What binds the look

| From | What it means here |
| --- | --- |
| REQ-413 | Any text on its background at 4.5:1 or more, in any theme mode and any accent. A see-through window's background is whatever happens to lie behind it, so this is worked out for the worst that can (section 3) |
| REQ-413 | Under a high-contrast theme the system's colours, as they are: no glass, no light, no shadow |
| REQ-412 | The mode and the accent reach every window at once, open ones too; so does the material |
| 1.2 of 04 | No setting for opacity or material. The glass is the look, not an option; the system's own switch for transparency effects is followed |
| 01's and 02's placement | A window's size and the boxes of its rows stay. Every new shape is drawn inside the box that was there |

## 2. The look

- **Ground.** A window is a pane: what is behind it shows through, blurred live by the system, under a tint of the
  theme. Light falls on it from above.
- **Edge.** A hairline border with a line of light just inside its top, and a fainter one inside its bottom.
- **Raised glass.** Controls, fields, lists, cards and the preview are a second, thicker pane on the first.
- **Accent.** What is selected or on is a filled, opaque pill with its own light and a small shadow.
- **Shapes.** Buttons, chips and choices are capsules. Cards have corners of 12 units, rows and fields of 9. A
  borderless window has the 8 the system gives it: blur is cut to the system's own corners, and only those.
- **Lines go.** Parts are told apart by panes and space. The hairlines left are short of the window's sides.
- **Disabled** controls lie flat: a hairline and no pane.
- **Under the pointer** a control keeps its pane and gets the hover on top.
- **The keyboard** shows as an accent border. On a control already filled with the accent it is a line in the text's
  colour inside a ring of the accent.
- **Switches.** On is the accent with the bead in the colour of its text, so the bead shows on every accent; off is an
  empty track.

| Window | What it became |
| --- | --- |
| Input window | The input row on the ground, the attached content as a capsule, the selected line a pill inset from the edges |
| Bar at the bottom of the input window | A raised layer with a hairline over it; a key is an outline, not a pane, since the bar is the one raised layer its texts may lie on |
| Plug-in panel | Capsule buttons, raised fields and lists, a rounded progress bar; a field's placeholder is now in the secondary colour, since the old one fell short of 4.5:1 |
| History window | The selected filter as a capsule, the others as one under the pointer; rows as in the input window; the preview on a raised card behind the pane's content, its info line 36 units high, from 24, to clear the card's corners |
| Management centre | The input window's row at the top and its edge around; the pages in a column on the ground, the one shown as a pill; settings on raised cards. A card is the one raised layer its texts may lie on, so a control on it has an outline and no pane of its own |
| Store and plug-in pages | Rows on the ground with a hairline between, the facts on a raised card. What asks first is an opaque card over a veil, since its texts may lie on nothing else; so are the words under a screenshot made large |
| Notice | Rounded by the system |
| Installer | New (`ft-ui`, `setup_window.rs`): the steps in a column on the ground, the one in hand a pill; plug-ins and hotkeys on raised cards. Three coloured lights lie under the ground, where whatever is behind the window is, so section 3 covers them; without glass there are none |
| A panel that is a talk | No glass: the ground has the colours of whom is asked (`docs/08-plugins/panel.md`, section 2). A test puts each text on every mixture of two such colours, with and without the veil at the side |

Not changed: the menus, the prompts and the small tools (Win32, `docs/07-gpui`, section 3) and the screenshot
helper's own windows. They follow the theme's colours as before. The capture screen has since got a glass of its own:
`docs/10-screenshot-overlay`.

## 3. Readable over anything

`ft_prefs_core::glass` holds the material as integers: the tint and how much it covers, the raised layer, the hover
layer. Each layer is black, white or the tint, so laying one over two grounds never swaps which is the lighter. The
hardest ground for a text is therefore known: for dark text, black behind the window and every darkening layer on;
for light text, white behind it and every lightening layer on. Every text colour is put through 04's `adjust`
against that one ground, two channel values further for the screen's own rounding. What passes there passes over
every wallpaper.

This is why the secondary text is darker (light theme) or lighter (dark theme) than on the old opaque ground, and
why a matched character may be a shade off the accent. The accent's fills are still the colour the 外观 page names.

The tests check the claim and not the reasoning: `glass::tests` in `ft-prefs-core` for 216 colours behind the window
with every preset, and for 216 custom accents over six; `theme::tests` in `ft-ui` on the colours GPUI is given,
with the light on the ground and on the accent in.

Two rules in `ft_ui::glass` keep the windows inside what is checked:

1. Under a text lie the ground, at most one raised layer and at most one hover, in that order.
2. Light that is not in the sum goes only the way that helps the text. Drop shadows go under opaque shapes only.

## 4. When there is no glass

| Case | Ground |
| --- | --- |
| The system's transparency effects are off (read with the mode, again at `WM_SETTINGCHANGE`) | The theme's opaque background; the shapes stay. On the light one a raised pane is a shade darker than the ground, since white on white would not show |
| Windows 10 | The same: a window blurred behind lags the pointer that drags it there |
| High contrast | The system's window colour; borders at full strength, no light, no shadow, no hover layer: a line of the system's highlight inside the shape says where the pointer is. Selected text in a field is the system's highlight pair |

A hidden window is told of a change of material at once, not at its next frame, so it does not come up in the old one.
GPUI turns the frame the system draws around the management centre with the system's mode; it is put back to the
palette's after it.

## 5. Where it lives

| Part | Place |
| --- | --- |
| Material, layers, text colours | `ft-prefs-core`, `glass.rs` |
| Glass or solid | `Palette::material`, from `System::transparency` (`palette.rs`) |
| Reading the system's switch | `ft-launcher-win`, `theme.rs`, the one reader of the system's look |
| The theme's colours for GPUI | `ft-ui`, `theme.rs` |
| Ground, edge, raised, accent, row mark; telling the system to blur | `ft-ui`, `glass.rs` |
| The bar that says where a list is, the light under the pointer in the two lists | `ft-ui`, `listing.rs` |

The blur is GPUI's own `WindowBackgroundAppearance::Blurred`; no dependency and no feature was added.

## 6. What this glass does not do

- **It does not bend light.** The system hands a window what is behind it already blurred and gives the program no
  pixels of it, so an edge cannot refract the picture behind. The edge's light stands in for that. Reading the screen
  instead would mean capturing whatever the person has open at every summon, and a picture that goes stale.
- **It does not move.** There is no motion between states, as `docs/07-gpui`, section 6 set aside. A selection that
  slides would also leave its text for a moment on neither ground it was checked on.
- **A pointer at rest lights nothing in the input and history windows.** They come up under wherever the pointer is
  standing, and a second marked row beside the selected one would say something nobody asked. Their rows light up once
  the person has moved the pointer in this showing, and not while they type (`ft-ui`, `listing::Pointer`).

## 7. Looking at it

`cargo run -p ft-launcher-win --example glass_gallery -- <input|pins|panel|history|centre|manage|store|shown> <light|dark> [solid|contrast]`
draws one window with made-up contents over a backdrop of strong colours, a black band and a white one. It takes no
focus, registers no hotkey and touches neither the data folder nor the clipboard. It prints the rectangle to take a
picture of, in which nothing else of the desktop shows. `store` is the plug-ins' pages over a made-up store, to be clicked; the example's own
comment has how it can start.
