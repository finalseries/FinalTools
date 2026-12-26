use ft_shot_core::{
    annotate::{AnnotatePrefs, Color, Thickness},
    watch::{Effect, Event, Monitor, IDLE},
    wire::{handshake, Error, FromHelper, ToHelper, VERSION},
};

fn prefs() -> AnnotatePrefs {
    AnnotatePrefs {
        color: Color {
            r: 0,
            g: 128,
            b: 255,
        },
        thickness: Thickness::THICK,
        mask: Thickness::MIN,
    }
}

#[test]
fn v4_only_accepts_rgb_and_known_thickness_in_both_directions() {
    assert_eq!(VERSION, 13);
    for version in 1..=3 {
        assert_eq!(handshake(version), FromHelper::Mismatch {});
    }
    let to = ToHelper::AnnotatePrefs(prefs());
    let from = FromHelper::AnnotatePrefs(prefs());
    assert_eq!(ToHelper::decode(&to.encode().unwrap()), Ok(to));
    assert_eq!(FromHelper::decode(&from.encode().unwrap()), Ok(from));
    for (key, value) in [
        ("/color/r", serde_json::json!(256)),
        ("/color/b", serde_json::json!(-1)),
        ("/color", serde_json::json!({"r":1,"g":2,"b":3,"pixels":[]})),
        ("/thickness", serde_json::json!("huge")),
        ("/thickness", serde_json::Value::Null),
        ("/thickness", serde_json::json!(0)),
        ("/mask", serde_json::json!(25)),
    ] {
        let mut json = serde_json::to_value(FromHelper::AnnotatePrefs(prefs())).unwrap();
        *json.pointer_mut(key).unwrap() = value;
        let body = serde_json::to_vec(&json).unwrap();
        let mut frame = (body.len() as u32).to_le_bytes().to_vec();
        frame.extend(body);
        assert_eq!(FromHelper::decode(&frame), Err(Error::InvalidMessage));
        assert_eq!(ToHelper::decode(&frame), Err(Error::InvalidMessage));
    }
}

#[test]
fn only_the_host_session_remembers_the_latest_preferences() {
    let start = |host: &mut Monitor, now| {
        host.handle(now, Event::Started);
        host.handle(now, Event::Message(Ok(FromHelper::Ready {})))
    };
    let mut host = Monitor::new(true);
    assert_eq!(start(&mut host, 0), [Effect::Ready]);
    for value in [AnnotatePrefs::default(), prefs()] {
        assert!(host
            .handle(1, Event::Message(Ok(FromHelper::AnnotatePrefs(value))))
            .is_empty());
    }
    for (now, msg) in [
        (IDLE, FromHelper::IdleExit {}),
        (IDLE + 20, FromHelper::Crashing {}),
    ] {
        host.handle(now, Event::Message(Ok(msg)));
        host.handle(now + 1, Event::Exited);
        assert_eq!(
            start(&mut host, now + 2),
            [
                Effect::Send(ToHelper::AnnotatePrefs(prefs())),
                Effect::Ready
            ]
        );
    }
    assert_eq!(start(&mut Monitor::new(true), 0), [Effect::Ready]);
}
