//! The host tells the helper the stored settings for recognitions
//! (SC-REQ-825), and a result window tells the host what changed there.
use ft_shot_core::{
    ocr::{Layout, Recognition, TextSize},
    watch::{Effect, Event, Monitor},
    wire::{FromHelper, ToHelper},
};

fn prefs(tag: Option<&str>) -> Recognition {
    Recognition {
        language: tag.map(str::to_owned),
        ..Recognition::default()
    }
}

fn change(tag: Option<&str>) -> Event {
    Event::Recognition(prefs(tag))
}

fn told(tag: Option<&str>) -> Effect {
    Effect::Send(ToHelper::Recognition(prefs(tag)))
}

fn ready(host: &mut Monitor, now: u64) -> Vec<Effect> {
    host.handle(now, Event::Message(Ok(FromHelper::Ready {})))
}

#[test]
fn the_messages_survive_the_wire() {
    let full = Recognition {
        language: Some("zh-Hans-CN".to_owned()),
        layout: Layout::Table,
        copy: true,
        picture: false,
        marks: true,
        size: TextSize::Huge,
    };
    for prefs in [Recognition::default(), full] {
        let to = ToHelper::Recognition(prefs.clone());
        assert_eq!(ToHelper::decode(&to.encode().unwrap()), Ok(to.clone()));
        let from = FromHelper::Recognition(prefs);
        assert_eq!(FromHelper::decode(&from.encode().unwrap()), Ok(from.clone()));
    }
}

#[test]
fn every_helper_learns_the_latest_settings_once_it_is_ready() {
    let mut host = Monitor::new(true);
    // Without a helper, and while it starts, there is no one to tell.
    assert!(host.handle(0, change(Some("en-US"))).is_empty());
    host.handle(1, Event::Started);
    assert!(host.handle(2, change(Some("ja"))).is_empty());
    assert_eq!(ready(&mut host, 3), [told(Some("ja")), Effect::Ready]);

    // Other settings are saved far more often than these change.
    assert!(host.handle(4, change(Some("ja"))).is_empty());
    assert_eq!(host.handle(5, change(None)), [told(None)]);

    host.handle(6, Event::Message(Ok(FromHelper::Crashing {})));
    assert!(host.handle(7, change(Some("ko"))).is_empty());
    host.handle(8, Event::Exited);
    host.handle(9, Event::Started);
    assert_eq!(ready(&mut host, 10), [told(Some("ko")), Effect::Ready]);
}

#[test]
fn a_change_in_a_result_window_is_stored_and_not_echoed() {
    let mut host = Monitor::new(true);
    host.handle(0, change(None));
    host.handle(1, Event::Started);
    ready(&mut host, 2);
    let said = |tag| Event::Message(Ok(FromHelper::Recognition(prefs(tag))));
    assert_eq!(
        host.handle(3, said(Some("ja"))),
        [Effect::Recognition(prefs(Some("ja")))]
    );
    assert!(host.handle(4, change(Some("ja"))).is_empty());
    // It could not be stored, so the helper goes back to what is.
    host.handle(5, said(Some("ko")));
    assert_eq!(host.handle(6, change(Some("ja"))), [told(Some("ja"))]);
}

/// 04's REQ-442.
#[test]
fn every_helper_learns_the_language_of_the_interface_before_anything_else() {
    use ft_common::lang::Lang;
    let told = |language| Effect::Send(ToHelper::Interface { language });
    let message = ToHelper::Interface { language: Lang::En };
    assert_eq!(ToHelper::decode(&message.encode().unwrap()), Ok(message));
    let mut host = Monitor::new(true);
    assert!(host.handle(0, Event::Interface(Lang::Zh)).is_empty());
    host.handle(1, Event::Started);
    assert!(host.handle(2, Event::Interface(Lang::En)).is_empty());
    host.handle(3, change(None));
    assert_eq!(
        ready(&mut host, 4),
        [told(Lang::En), Effect::Send(ToHelper::Recognition(prefs(None))), Effect::Ready]
    );
    assert!(host.handle(5, Event::Interface(Lang::En)).is_empty());
    assert_eq!(host.handle(6, Event::Interface(Lang::Zh)), [told(Lang::Zh)]);
}

/// SC-REQ-1145, 1146: as with the sound panel below.
#[test]
fn every_helper_learns_what_was_chosen_beside_a_recording() {
    use ft_shot_core::record::{Choices, Format, GifRate, GifSize};
    let gif = Choices { format: Format::Gif, size: GifSize::Half, rate: GifRate::Ten };
    let to = ToHelper::Choices(gif);
    assert_eq!(ToHelper::decode(&to.encode().unwrap()), Ok(to));
    let from = FromHelper::Choices(gif);
    assert_eq!(FromHelper::decode(&from.encode().unwrap()), Ok(from));

    let told = |choices| [Effect::Send(ToHelper::Choices(choices)), Effect::Choices(choices), Effect::Ready];
    let mut host = Monitor::new(true);
    assert!(host.handle(0, Event::Choices(gif)).is_empty());
    host.handle(1, Event::Started);
    assert_eq!(ready(&mut host, 2), told(gif));
    let other = Choices { rate: GifRate::Twenty, ..gif };
    let said = Event::Message(Ok(FromHelper::Choices(other)));
    assert_eq!(host.handle(3, said), [Effect::Choices(other)]);
    host.handle(4, Event::Message(Ok(FromHelper::Crashing {})));
    host.handle(5, Event::Exited);
    host.handle(6, Event::Started);
    assert_eq!(ready(&mut host, 7), told(other));
}

/// SC-REQ-1138, 1139: what the sound panel of a recording keeps is stored by
/// the host, and every helper starts with it. The host hears that it does.
#[test]
fn every_helper_learns_what_the_sound_panel_kept() {
    use ft_shot_core::record::{Microphone, Sounds, Volume};
    let sounds = |percent| Sounds {
        microphone: Some(Microphone { id: "{0.0.1.00000000}.{a}".to_owned(), name: "麦克风".to_owned() }),
        microphone_volume: Volume::try_from(percent).unwrap(),
        ..Sounds::default()
    };
    let told = |percent| Effect::Send(ToHelper::Sounds(sounds(percent)));
    let to = ToHelper::Sounds(sounds(150));
    assert_eq!(ToHelper::decode(&to.encode().unwrap()), Ok(to));
    let from = FromHelper::Sounds(sounds(0));
    assert_eq!(FromHelper::decode(&from.encode().unwrap()), Ok(from));

    let mut host = Monitor::new(true);
    assert!(host.handle(0, Event::Sounds(sounds(150))).is_empty());
    host.handle(1, Event::Started);
    assert_eq!(ready(&mut host, 2), [told(150), Effect::Sounds(sounds(150)), Effect::Ready]);
    let said = Event::Message(Ok(FromHelper::Sounds(sounds(80))));
    assert_eq!(host.handle(3, said), [Effect::Sounds(sounds(80))]);
    host.handle(4, Event::Message(Ok(FromHelper::Crashing {})));
    host.handle(5, Event::Exited);
    host.handle(6, Event::Started);
    assert_eq!(ready(&mut host, 7), [told(80), Effect::Sounds(sounds(80)), Effect::Ready]);
}
