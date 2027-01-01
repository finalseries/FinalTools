use ft_shot_core::{
    notice::{HostNotice, Notice, SaveError},
    settings::{Context, Document, Key, Settings},
    watch::{Effect, Event, Monitor},
    wire::{handshake, Error, FromHelper, SaveFolder, SaveOptions, ToHelper, VERSION},
};

const CTX: Context<'static> = Context {
    pictures: r"C:\Pictures",
    videos: r"C:\Videos",
    installed: &|_| false,
};

fn request(id: u64) -> Event {
    Event::Message(Ok(FromHelper::RequestSaveContext { id }))
}

fn ready(m: &mut Monitor, now: u64) {
    m.handle(now, Event::Started);
    assert_eq!(
        m.handle(now, Event::Message(Ok(FromHelper::Ready {}))),
        [Effect::Ready]
    );
}

#[test]
fn session_directory_outlives_the_helper_but_never_the_host() {
    let mut m = Monitor::new(true);
    ready(&mut m, 0);
    let initial = Effect::SaveContext {
        id: 1,
        previous: None,
    };
    assert_eq!(m.handle(1, request(1)), [initial]);
    let folder = SaveFolder::try_from(r"C:\private\sub".to_owned()).unwrap();
    let file_name = "shot (2).png".to_owned().try_into().unwrap();
    let saved = FromHelper::Saved {
        folder: folder.clone(),
        file_name,
    };
    let decoded = FromHelper::decode(&saved.encode().unwrap()).unwrap();
    assert_eq!(saved, decoded);
    assert!(!format!("{decoded:?}").contains("private"));
    let effects = m.handle(2, Event::Message(Ok(decoded)));
    let [Effect::Notify(HostNotice::Helper(n))] = &effects[..] else {
        panic!()
    };
    assert_eq!(n.text(), "已保存 shot (2).png");
    let fail = FromHelper::Notice(Notice::SaveFailed {
        reason: SaveError::DiskFull,
    });
    m.handle(3, Event::Message(Ok(fail)));
    m.handle(4, Event::Message(Ok(FromHelper::IdleExit {})));
    m.handle(5, Event::Exited);
    ready(&mut m, 6);
    assert_eq!(
        m.handle(6, request(2)),
        [Effect::SaveContext {
            id: 2,
            previous: Some(folder)
        }]
    );
    let mut fresh = Monitor::new(true);
    ready(&mut fresh, 7);
    assert_eq!(
        fresh.handle(7, request(3)),
        [Effect::SaveContext {
            id: 3,
            previous: None
        }]
    );
}

#[test]
fn v3_save_context_is_typed_bounded_and_redacted() {
    assert_eq!(VERSION, 22);
    assert_eq!(handshake(2), FromHelper::Mismatch {});
    let mut options = SaveOptions::from(&Settings::defaults(&CTX));
    let msg = ToHelper::SaveContext {
        id: 9,
        previous: Some(r"C:\private".to_owned().try_into().unwrap()),
        options: Some(options.clone()),
    };
    assert_eq!(ToHelper::decode(&msg.encode().unwrap()).unwrap(), msg);
    assert!(!format!("{msg:?}").contains("private"));
    for path in [
        "",
        "relative",
        r"C:\..\secret",
        r"\\server",
        r"\\server\share\..\secret",
        r"C:\x:stream",
    ] {
        assert!(SaveFolder::try_from(path.to_owned()).is_err());
    }
    // Also a folder on the network (SC-REQ-309).
    for path in [
        r"\\server\share",
        r"\\server\share\a\b",
        r"\\?\UNC\server\share\a",
        r"\\?\D:\a",
    ] {
        assert_eq!(SaveFolder::try_from(path.to_owned()).unwrap().path(), path);
    }
    let lower = SaveFolder::try_from(r"\\?\unc\Server\unc\a".to_owned()).unwrap();
    assert_eq!(lower.path(), r"\\?\UNC\Server\unc\a");
    assert!(SaveFolder::try_from(format!("C:\\{}", "x".repeat(32_768))).is_err());
    options.quality = 0;
    let invalid = ToHelper::SaveContext {
        id: 1,
        previous: None,
        options: Some(options),
    };
    assert_eq!(invalid.encode(), Err(Error::InvalidMessage));
    let json = br#"{"type":"saved","folder":"../bad","file_name":"a.png"}"#;
    let mut frame = (json.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(json);
    assert_eq!(FromHelper::decode(&frame), Err(Error::InvalidMessage));
}

#[test]
fn bad_save_values_use_the_effective_defaults_with_both_keys_reported() {
    for (quality, folder) in [("0", r#""""#), ("101", "1"), ("1.5", r#""relative""#)] {
        let text = format!(r#"{{"v":1,"data":{{"quality":{quality},"folder":{folder}}}}}"#);
        let doc = Document::read(Some(&text)).unwrap();
        let (effective, invalid) = doc.effective(&CTX);
        assert!(invalid.contains(&Key::Quality) && invalid.contains(&Key::Folder));
        assert_eq!(effective.quality, 85);
        assert_eq!(effective.folder, CTX.pictures);
    }
}
