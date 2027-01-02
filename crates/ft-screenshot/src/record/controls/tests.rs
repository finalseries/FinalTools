use super::{
    super::{
        bar::{instead, passwords, paused, rough, soundless, unheard, unseen},
        tests::{gdi, screen},
    },
    toolbar::Button as Mark,
    *,
};
use ft_common::lang::{self, Lang};
use ft_shot_core::record::{made_text, silent, Deaf, Ended, Refusal, SECOND};

fn common(on: bool, tools: Tools) -> Common {
    let switch = Switch { on, enabled: true };
    Common {
        system: switch,
        microphone: switch,
        drawn: Drawn {
            keys: on,
            shown: Shown::Shortcuts,
            pointer: on,
        },
        tools,
        format: Format::Mp4,
    }
}

const MARKS: Marks = Marks {
    tool: Some(Tool::Arrow),
    color: Color::RED,
    styled: true,
    undo: true,
    redo: false,
    clear: true,
};
const SIZE: (i32, i32) = (1920, 1080);

fn sound_panel(microphones: usize) -> Panel {
    let loud = Loud {
        switch: Switch {
            on: true,
            enabled: true,
        },
        volume: Volume::PLAIN,
    };
    let list = (0..microphones).map(|n| Choice {
        button: Some(Button::Microphone(n.checked_sub(1))),
        name: format!("麦克风 {n} (USB Audio Device with a name that is long)"),
        detail: "默认".to_owned(),
        chosen: n == 0,
    });
    Panel::Sounds(SoundPanel {
        system: loud,
        microphone: loud,
        list: list.collect(),
    })
}

fn style_panel() -> Panel {
    Panel::Style(StylePanel {
        mask: false,
        size: Thickness::MEDIUM,
        color: Some((Color::RED, Hsv::default())),
        layer: Some(Layer {
            at: 1,
            of: 2,
            up: true,
            down: false,
        }),
    })
}

fn gif(tools: Tools) -> Common {
    let off = Switch {
        on: false,
        enabled: false,
    };
    Common {
        system: off,
        microphone: off,
        format: Format::Gif,
        ..common(true, tools)
    }
}

fn gif_panel(make: bool) -> Panel {
    Panel::Gif(GifPanel {
        choices: Choices::default(),
        film: (1920, 1080),
        make,
    })
}

fn keys_panel(shown: Shown) -> Panel {
    Panel::Keys(Drawn {
        keys: true,
        shown,
        pointer: true,
    })
}

const ALL_AFTER: After = After {
    gif: false,
    film: true,
    again: true,
    copied: false,
};

fn faces() -> Vec<Face> {
    let with = |mut face: Face, notes: &[&'static str], panel| {
        (face.notes, face.panel) = (notes.to_vec(), panel);
        face
    };
    let open = common(true, Tools::Open(MARKS));
    let closed = common(true, Tools::Closed);
    let never = common(false, Tools::Never);
    let denied = Source::Microphone.why(Deaf::Denied);
    let gone = silent(&[Source::Microphone]).unwrap();
    let running = |film, common, paused| Face::running(film, common, paused);
    vec![
        Face::ready(SIZE, &closed, true, true),
        with(
            Face::ready(SIZE, &open, true, true),
            &[],
            Some(style_panel()),
        ),
        with(
            Face::ready((64, 64), &closed, true, true),
            &[denied, passwords()],
            Some(sound_panel(LISTED)),
        ),
        with(
            Face::ready(SIZE, &never, false, false),
            &[Refusal::SeveralMonitors.text()],
            None,
        ),
        with(
            Face::ready(SIZE, &closed, false, true),
            &[Refusal::NoRoom.text(), instead(), unheard()],
            None,
        ),
        Face::counting(3, &closed, true),
        Face::counting(1, &open, true),
        with(running(0, &never, false), &[rough()], None),
        with(running(0, &closed, false), &[gone, passwords()], None),
        with(
            running(3 * 3600 * SECOND, &open, true),
            &[paused(), unseen()],
            Some(style_panel()),
        ),
        with(running(0, &open, false), &[], Some(sound_panel(2))),
        with(
            running(0, &open, false),
            &[passwords()],
            Some(keys_panel(Shown::All)),
        ),
        with(
            Face::ready((64, 64), &closed, true, true),
            &[],
            Some(keys_panel(Shown::Shortcuts)),
        ),
        Face::saving(),
        Face::told(Ended::Finished.text("錄屏 20261228-101112.mp4"), ALL_AFTER),
        with(
            Face::told(
                made_text(Ended::Finished, "錄屏 20261228-101112.gif", 88 << 20),
                After {
                    gif: true,
                    ..ALL_AFTER
                },
            ),
            &[],
            Some(gif_panel(true)),
        ),
        Face::told(
            Ended::DiskLow.text("錄屏 20261228-101112（未完成）.mp4"),
            After::default(),
        ),
        Face::making(42, 13 << 20),
        with(
            Face::ready(SIZE, &gif(Tools::Open(MARKS)), true, true),
            &[soundless()],
            Some(gif_panel(false)),
        ),
        Face::running(0, &gif(Tools::Closed), false),
    ]
}

const PART_LOW: DesktopRect = DesktopRect {
    top: 100,
    bottom: 400,
    ..PART
};
const PART: DesktopRect = DesktopRect {
    left: 400,
    top: 200,
    right: 1200,
    bottom: 800,
};

fn slot(plan: &Plan, button: Button) -> DesktopRect {
    let mut slots = plan.slots().iter();
    slots.find(|slot| slot.button == button).unwrap().r
}

/// SC-REQ-1102, 1120: in this order, on one bar.
#[test]
fn everything_is_on_one_bar() {
    let _guard = gdi();
    let on = screen(1920, 1080, 96);
    let buttons = |face: &Face| -> Vec<_> {
        let plan = Plan::of(face, on, PART, None, true, None);
        plan.slots().iter().map(|slot| slot.button).collect()
    };
    let switches = [
        Button::Annotate,
        Button::Sound(Source::System),
        Button::Sound(Source::Microphone),
        Button::Sounds,
        Button::Keys,
        Button::KeysPanel,
        Button::Pointer,
    ];
    let closed = common(true, Tools::Closed);
    let ready = buttons(&Face::ready(SIZE, &closed, true, true));
    assert_eq!(ready[..7], switches);
    let last = [Button::Mp4, Button::Gif, Button::Cancel, Button::Start];
    assert_eq!(ready[7..], last);
    let counting = buttons(&Face::counting(3, &closed, true));
    assert_eq!(counting, ready);
    let running = buttons(&Face::running(0, &closed, false));
    assert_eq!(running[..7], switches);
    let last = [
        Button::Pause,
        Button::Again,
        Button::Abandon,
        Button::Finish,
    ];
    assert_eq!(running[7..], last);
    let paused = buttons(&Face::running(0, &closed, true));
    assert_eq!(paused[7], Button::Resume);
    let open = buttons(&Face::running(0, &common(true, Tools::Open(MARKS)), false));
    let mut tools: Vec<_> = [
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Line,
        Tool::Freehand,
        Tool::Text,
        Tool::Number,
        Tool::Mosaic,
        Tool::Blur,
    ]
    .map(|tool| Button::Mark(Mark::Tool(tool)))
    .to_vec();
    tools.extend([
        Button::Mark(Mark::Pointer),
        Button::Style,
        Button::Mark(Mark::Undo),
        Button::Mark(Mark::Redo),
        Button::Mark(Mark::Clear),
    ]);
    assert_eq!(open[..tools.len()], tools);
    assert_eq!(open[tools.len()..], running);
}

#[test]
fn every_button_takes_its_click_and_is_drawn() {
    let _guard = gdi();
    let mut texts = Texts::new();
    for (turn, dpi) in [96, 144, 192].into_iter().enumerate() {
        let on = screen(3840, 2160, dpi);
        for (n, face) in faces().into_iter().enumerate() {
            let plan = Plan::of(&face, on, PART, None, true, None);
            for slot in plan.slots() {
                // A field has its own small ones over it nowhere.
                assert_eq!(
                    plan.hit(center(slot.r)),
                    slot.enabled.then_some(slot.button),
                    "{slot:?}"
                );
                let r = slot.r;
                let on_plate = [Some(plan.bar), plan.panel].into_iter().flatten();
                let mut on_plate = on_plate.map(|plate| r.intersection(plate) == Some(r));
                assert!(on_plate.any(|on| on), "{slot:?}");
            }
            // To paint takes long here, so each is painted in one size.
            if n % 3 != turn {
                continue;
            }
            let area = plan.area();
            let mut pixels = plan.paint(&mut texts, None, None).unwrap();
            assert_eq!(pixels.len() as i32, area.width() * area.height() * 4);
            // Dark plates, and nothing between them, where a click goes through.
            let alpha = |at: Point| {
                let Point { x, y } = area.local(at);
                pixels[((y * area.width() + x) * 4 + 3) as usize]
            };
            for slot in plan.slots() {
                assert_eq!(alpha(center(slot.r)), 255);
            }
            if let Some(plate) = plan.panel.or(plan.notes) {
                let between = Point {
                    x: center(plate).x,
                    y: if plate.top > plan.bar.top {
                        plan.bar.bottom + 2
                    } else {
                        plan.bar.top - 2
                    },
                };
                assert_eq!(alpha(between), 0);
            }
            let dark = pixels.clone();
            plan.light(&mut pixels, [0; 2]).unwrap();
            assert!(pixels == dark);
        }
    }
}

/// SC-REQ-1154: the warning is not cut off.
#[test]
fn what_is_said_of_the_keys_has_room() {
    let _guard = gdi();
    for lang in [Lang::Zh, Lang::En] {
        lang::with(lang, || {
            for dpi in [96, 120, 144, 192] {
                let laid = Laid::of(&keys_panel(Shown::All), dpi);
                let mut choices = 0;
                for (part, r) in &laid.parts {
                    if let Part::Explained(choice) = part {
                        choices += 1;
                        let room = r.width() - at(dpi, 40);
                        assert!(wide(&choice.name, 13, dpi) <= room);
                        assert!(wide(&choice.detail, 12, dpi) <= room, "{}", choice.detail);
                    }
                }
                assert_eq!(choices, 2);
            }
        });
    }
}

/// SC-REQ-1104, 1142: the user aims at 完成 while everything else changes.
#[test]
fn what_is_on_the_right_stays_where_it_is() {
    let _guard = gdi();
    for on in [
        screen(1920, 1080, 96),
        screen(2560, 1440, 144),
        screen(1280, 720, 96),
    ] {
        let s = on.dpi as i32;
        // Far enough on the right for the tools.
        let region = DesktopRect {
            left: on.rect.right - 60 - 5 * s,
            top: 60,
            right: on.rect.right - 60,
            bottom: on.rect.bottom - 2 * s,
        };
        let place =
            |face: &Face, button| slot(&Plan::of(face, on, region, None, true, None), button);
        let closed = common(true, Tools::Closed);
        let first = Face::ready(SIZE, &closed, true, true);
        let start = place(&first, Button::Start);
        let sound = Button::Sound(Source::Microphone);
        let (sound_at, keys) = (place(&first, sound), place(&first, Button::Keys));
        for open in [Tools::Closed, Tools::Open(MARKS)] {
            for on in [true, false] {
                for notes in [&[][..], &[rough(), unheard()]] {
                    for panel in [None, Some(sound_panel(4))] {
                        let common = common(on, open);
                        let of = [
                            (Face::ready((64, 64), &common, true, true), Button::Start),
                            (Face::counting(3, &common, true), Button::Start),
                            (Face::running(0, &common, false), Button::Finish),
                            (Face::running(0, &common, true), Button::Finish),
                            (
                                Face::running(30 * 3600 * SECOND, &common, false),
                                Button::Finish,
                            ),
                        ];
                        for (mut face, last) in of {
                            (face.notes, face.panel) = (notes.to_vec(), panel.clone());
                            assert_eq!(place(&face, last), start);
                            assert_eq!(place(&face, sound), sound_at);
                            assert_eq!(place(&face, Button::Keys), keys);
                        }
                    }
                }
            }
        }
    }
}

/// SC-REQ-1142: only as far as it has to, and back again.
#[test]
fn it_moves_only_if_the_tools_have_no_room() {
    let _guard = gdi();
    let on = screen(1920, 1080, 96);
    let of = |left, tools| {
        let region = DesktopRect {
            left,
            right: left + 400,
            ..PART
        };
        let face = Face::running(0, &common(true, tools), false);
        Plan::of(&face, on, region, None, true, None).bar
    };
    for left in (0..1500).step_by(50) {
        let (closed, open) = (of(left, Tools::Closed), of(left, Tools::Open(MARKS)));
        assert_eq!((closed.top, closed.bottom), (open.top, open.bottom));
        assert!(open.width() > closed.width());
        let room = closed.right >= open.width();
        assert!(if room {
            open.right == closed.right
        } else {
            open.left == 0
        });
    }
    assert_eq!(of(0, Tools::Open(MARKS)).left, 0);
}

/// SC-REQ-1111, 1137, 1142.
#[test]
fn the_plates_are_beside_each_other_and_on_the_screen() {
    let _guard = gdi();
    let screens = [
        screen(1920, 1080, 96),
        screen(2560, 1440, 144),
        screen(3840, 2160, 192),
        screen(1366, 768, 96),
        screen(1280, 720, 120),
        screen(700, 1000, 96),
        screen(1080, 1920, 192),
    ];
    // Under every button in turn, for all of them each time take many seconds,
    // in which no other test gets to its windows. A face has another turn in
    // each region, and all of them in the end.
    const TURNS: usize = 11;
    let mut turn = 0;
    for on in screens {
        let (w, h) = (on.rect.right, on.rect.bottom);
        let part = |left, top, right, bottom| DesktopRect {
            left: w * left / 100,
            top: h * top / 100,
            right: w * right / 100,
            bottom: h * bottom / 100,
        };
        let regions = [
            on.rect,
            part(20, 20, 60, 70),
            part(0, 0, 30, 30),
            part(70, 70, 100, 100),
            part(0, 10, 100, 100),
            part(30, 0, 60, 100),
        ];
        for region in regions {
            let corners = [
                None,
                Some(Point { x: w, y: h / 2 }),
                Some(Point { x: w / 2, y: 0 }),
            ];
            for (face, corner) in faces()
                .into_iter()
                .flat_map(|face| corners.map(|corner| (face.clone(), corner)))
            {
                let plan = Plan::of(&face, on, region, corner, true, None);
                assert_eq!(plan.bar.intersection(on.rect), Some(plan.bar));
                assert!(!plan.cramped, "{on:?} {region:?} {face:?}");
                assert_eq!(plan.panel.is_some(), face.panel.is_some());
                assert_eq!(plan.notes.is_some(), !face.notes.is_empty());
                let buttons: Vec<_> = plan.slots().iter().map(|slot| slot.button).collect();
                let hovers = buttons.into_iter().skip(turn % TURNS).step_by(TURNS);
                turn += 1;
                let apart = |plan: &Plan| {
                    let plates = [Some(plan.bar), plan.panel, plan.notes, plan.tip()];
                    let plates: Vec<_> = plates.into_iter().flatten().collect();
                    for (n, r) in plates.iter().enumerate() {
                        assert_eq!(r.intersection(on.rect), Some(*r), "{on:?} {region:?}");
                        for other in &plates[..n] {
                            assert_eq!(r.intersection(*other), None, "{on:?} {region:?}");
                        }
                    }
                };
                apart(&plan);
                for hover in hovers {
                    apart(&Plan::of(&face, on, region, corner, true, Some(hover)));
                }
                // Right beside the bar, not beyond the notes.
                if let Some(panel) = plan.panel {
                    let gap = (panel.top - plan.bar.bottom).max(plan.bar.top - panel.bottom);
                    assert!(gap > 0 && gap <= 8 * on.dpi as i32 / 96);
                }
            }
        }
    }
}

/// SC-REQ-1111: outside the region if there is room, and where it would be in
/// the film nothing of it is ever inside.
#[test]
fn nothing_is_over_the_region_without_need() {
    let _guard = gdi();
    let on = screen(1920, 1080, 96);
    let layout = Layout::new(vec![on]).unwrap();
    for face in faces() {
        let free = Plan::of(&face, on, PART, None, true, None);
        assert!(
            !free.inside && free.bar.intersection(PART).is_none(),
            "{:?} {face:?}",
            free.bar
        );
        let whole = Plan::of(&face, on, on.rect, None, true, None);
        assert!(whole.inside && !whole.cramped);
        for bottom in (300..1080).step_by(40) {
            let region = DesktopRect { bottom, ..PART };
            for button in [None, Some(Button::Keys), Some(Button::Sounds)] {
                let filmed = Plan::of(&face, on, region, None, false, button);
                if !filmed.inside {
                    assert_eq!(filmed.area().intersection(region), None, "{bottom}");
                }
                let kept =
                    |r: Option<DesktopRect>| r.is_some_and(|r| r.intersection(region).is_none());
                assert_eq!(
                    filmed.cramped,
                    face.panel.is_some()
                        && !(kept(filmed.panel) && (kept(filmed.notes) || face.notes.is_empty()))
                );
            }
        }
    }
    let mut face = Face::ready(SIZE, &common(true, Tools::Never), true, true);
    face.panel = Some(sound_panel(3));
    let tall = DesktopRect {
        top: 100,
        bottom: 980,
        ..PART
    };
    assert!(Plan::of(&face, on, tall, None, false, None).cramped);
    for shown in Shown::ALL {
        assert!(fits_beside(&layout, PART, shown));
        assert!(!fits_beside(&layout, on.rect, shown));
    }
}

/// Why it can not start is said in any case, and a panel can be closed.
#[test]
fn a_note_goes_before_the_panel() {
    const LONG: &str =
        "It is long enough to be above or below the panel, and not beside it, wherever the bar is.";
    let _guard = gdi();
    let on = screen(1280, 432, 96);
    let mut face = Face::ready(SIZE, &common(true, Tools::Never), false, true);
    let mut cramped = 0;
    for x in [700, 1000, 1280] {
        let plan = |face: &Face| Plan::of(face, on, PART_LOW, Some(Point { x, y: 0 }), true, None);
        for lines in 1..=16 {
            (face.notes, face.panel) = (vec![LONG; lines], None);
            let alone = plan(&face);
            assert!(alone.notes.is_some() && !alone.cramped);
            face.panel = Some(sound_panel(LISTED));
            let both = plan(&face);
            assert_eq!(both.cramped, both.notes.is_none() || both.panel.is_none());
            cramped += usize::from(both.cramped);
        }
    }
    assert!(cramped > 0);
}

/// SC-REQ-1140: only of a source that is on, and only on its plate.
#[test]
fn a_level_is_beside_its_source() {
    let _guard = gdi();
    let on = screen(1920, 1080, 96);
    let mut both = common(true, Tools::Closed);
    let lit = |common: &Common, levels, panel| {
        let mut face = Face::ready(SIZE, common, true, true);
        face.panel = panel;
        let plan = Plan::of(&face, on, PART, None, true, None);
        let dark = plan.paint(&mut Texts::new(), None, None).unwrap();
        let mut light = dark.clone();
        plan.light(&mut light, levels).unwrap();
        let area = plan.area();
        let same = dark.chunks(4).zip(light.chunks(4)).map(|(a, b)| a == b);
        let changed: Vec<_> = (0..)
            .zip(same)
            .filter(|(_, same)| !same)
            .map(|(n, _)| Point {
                x: area.left + n % area.width(),
                y: area.top + n / area.width(),
            })
            .collect();
        (plan, changed)
    };
    let (plan, some) = lit(&both, [LEVELS / 2, 0], None);
    let speaker = slot(&plan, Button::Sound(Source::System));
    assert!(!some.is_empty() && some.iter().all(|at| speaker.contains(*at)));
    let (_, more) = lit(&both, [LEVELS, 0], None);
    assert!(more.len() > some.len() * 3 / 2);
    let (plan, some) = lit(&both, [0, LEVELS / 2], Some(sound_panel(1)));
    let microphone = slot(&plan, Button::Sound(Source::Microphone));
    let (bar, panel): (Vec<Point>, Vec<Point>) =
        some.iter().copied().partition(|at| plan.bar.contains(*at));
    assert!(!bar.is_empty() && bar.iter().all(|at| microphone.contains(*at)));
    let plate = plan.panel.unwrap();
    assert!(!panel.is_empty() && panel.iter().all(|at| plate.contains(*at)));
    both.microphone.on = false;
    assert!(lit(&both, [0, LEVELS], None).1.is_empty());
}
