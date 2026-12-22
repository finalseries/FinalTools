//! The host tells the helper the stored recognition language (SC-REQ-825).
use ft_shot_core::{
    watch::{Effect, Event, Monitor},
    wire::{FromHelper, ToHelper},
};

fn change(tag: Option<&str>) -> Event {
    Event::Language(tag.map(str::to_owned))
}

fn told(tag: Option<&str>) -> Effect {
    Effect::Send(ToHelper::Language {
        tag: tag.map(str::to_owned),
    })
}

fn ready(host: &mut Monitor, now: u64) -> Vec<Effect> {
    host.handle(now, Event::Message(Ok(FromHelper::Ready {})))
}

#[test]
fn the_message_survives_the_wire() {
    for tag in [None, Some("zh-Hans-CN".to_owned())] {
        let message = ToHelper::Language { tag };
        assert_eq!(
            ToHelper::decode(&message.encode().unwrap()),
            Ok(message.clone())
        );
    }
}

#[test]
fn every_helper_learns_the_latest_language_once_it_is_ready() {
    let mut host = Monitor::new(true);
    // Without a helper, and while it starts, there is no one to tell.
    assert!(host.handle(0, change(Some("en-US"))).is_empty());
    host.handle(1, Event::Started);
    assert!(host.handle(2, change(Some("ja"))).is_empty());
    assert_eq!(ready(&mut host, 3), [told(Some("ja")), Effect::Ready]);

    // Other settings are saved far more often than this one changes.
    assert!(host.handle(4, change(Some("ja"))).is_empty());
    assert_eq!(host.handle(5, change(None)), [told(None)]);

    host.handle(6, Event::Message(Ok(FromHelper::Crashing {})));
    assert!(host.handle(7, change(Some("ko"))).is_empty());
    host.handle(8, Event::Exited);
    host.handle(9, Event::Started);
    assert_eq!(ready(&mut host, 10), [told(Some("ko")), Effect::Ready]);
}
