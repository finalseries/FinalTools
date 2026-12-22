use ft_shot_core::{
    notice::*,
    settings::{Context, Settings},
    wire::*,
};

fn frame(json: &[u8]) -> Vec<u8> {
    let mut bytes = (json.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(json);
    bytes
}

fn settings() -> Settings {
    Settings::defaults(&Context {
        pictures: r"C:\Pictures",
        installed: &|_| false,
    })
}

#[test]
fn test_actions_require_the_acceptance_feature() {
    let names = [
        "test_overlay",
        "test_crash",
        "test_hang_ui",
        "test_hang_process",
        "test_fail_allocation",
    ];
    #[cfg(not(feature = "shot-test-actions"))]
    assert!(TEST_ACTIONS.is_empty());
    #[cfg(feature = "shot-test-actions")]
    assert_eq!(TEST_ACTIONS.len(), names.len());

    for (index, name) in names.into_iter().enumerate() {
        let mut run = serde_json::to_value(ToHelper::Run {
            action: Action::Capture,
            trigger_window: 0,
            settings: Box::new(settings()),
        })
        .unwrap();
        run["action"] = name.into();
        let bytes = frame(&serde_json::to_vec(&run).unwrap());
        match TEST_ACTIONS.get(index) {
            Some(expected) => {
                let decoded = ToHelper::decode(&bytes).unwrap();
                assert!(matches!(decoded, ToHelper::Run { action, .. } if action == *expected));
                assert_eq!(ToHelper::decode(&decoded.encode().unwrap()), Ok(decoded));
            }
            None => assert_eq!(ToHelper::decode(&bytes), Err(Error::InvalidMessage)),
        }
    }
}

#[test]
fn length_limits_apply_in_both_directions() {
    let mut run = ToHelper::Run {
        action: Action::Capture,
        trigger_window: 9,
        settings: Box::new(settings()),
    };
    let room = MAX_JSON + 4 - run.encode().unwrap().len();
    if let ToHelper::Run { settings, .. } = &mut run {
        settings.folder.push_str(&"a".repeat(room));
    }
    let bytes = run.encode().unwrap();
    assert_eq!(&bytes[..4], &(MAX_JSON as u32).to_le_bytes());
    assert_eq!(ToHelper::decode(&bytes), Ok(run.clone()));
    if let ToHelper::Run { settings, .. } = &mut run {
        settings.folder.push('a');
    }
    assert_eq!(run.encode(), Err(Error::Oversize));
    for len in [MAX_JSON as u32 + 1, u32::MAX] {
        assert_eq!(FromHelper::decode(&len.to_le_bytes()), Err(Error::Oversize));
    }
}

#[test]
fn no_partial_frame_or_binary_tail() {
    let mut bytes = FromHelper::Ready {}.encode().unwrap();
    for end in 0..bytes.len() {
        assert_eq!(FromHelper::decode(&bytes[..end]), Err(Error::Truncated));
    }
    bytes.push(0);
    assert_eq!(FromHelper::decode(&bytes), Err(Error::Trailing));
}

#[test]
fn reject_unknown_messages_wrong_direction_and_free_form_content() {
    for body in [
        b"\xff".as_slice(),
        b"",
        b"{",
        br#"{"type":"unknown"}"#,
        br#"{"type":"ping"}"#,
        br#"{"type":"pong","pixels":[1]}"#,
        br#"{"type":"notice","code":"saved","args":{"file_name":"../a.png"}}"#,
        br#"{"type":"notice","code":"saved","args":{"file_name":"a.jpg","text":"secret"}}"#,
        br#"{"type":"notice","code":"ocr_no_text","args":"secret"}"#,
        br#"{"type":"notice","code":"copy_failed","text":"secret"}"#,
    ] {
        assert_eq!(FromHelper::decode(&frame(body)), Err(Error::InvalidMessage), "{body:?}");
    }
}

#[test]
fn handshake_and_messages_round_trip() {
    assert_eq!(handshake(VERSION), FromHelper::Ready {});
    assert_eq!(handshake(VERSION + 1), FromHelper::Mismatch {});
    for msg in [
        ToHelper::Hello { version: VERSION },
        ToHelper::Ping {},
        ToHelper::Quit {
            reason: QuitReason::Shutdown,
        },
    ] {
        assert_eq!(ToHelper::decode(&msg.encode().unwrap()), Ok(msg));
    }
    let saved = Notice::Saved {
        file_name: "截图 (2).png".to_owned().try_into().unwrap(),
    };
    assert_eq!(saved.text(), "已保存 截图 (2).png");
    for msg in [
        FromHelper::Ready {},
        FromHelper::Mismatch {},
        FromHelper::Pong {},
        FromHelper::State(State::default()),
        FromHelper::Notice(saved),
        FromHelper::Notice(Notice::CopyFailed),
        FromHelper::Notice(Notice::SaveFailed {
            reason: SaveError::DiskFull,
        }),
        FromHelper::IdleExit {},
        FromHelper::Crashing {},
    ] {
        assert_eq!(FromHelper::decode(&msg.encode().unwrap()), Ok(msg));
    }
}

#[test]
fn runs_own_their_settings_snapshots() {
    let mut current = settings();
    let first = ToHelper::Run {
        action: Action::Ocr,
        trigger_window: 3,
        settings: Box::new(current.clone()),
    };
    current.quality = 3;
    let ToHelper::Run { settings, .. } = ToHelper::decode(&first.encode().unwrap()).unwrap() else {
        panic!()
    };
    assert_eq!(settings.quality, 85);
    assert_eq!(current.quality, 3);
}

#[test]
fn reject_invalid_settings_on_the_wire() {
    let mut snapshot = settings();
    snapshot.quality = 0;
    let run = ToHelper::Run {
        action: Action::Capture,
        trigger_window: 1,
        settings: Box::new(snapshot),
    };
    assert_eq!(run.encode(), Err(Error::InvalidMessage));
    let bytes = frame(&serde_json::to_vec(&run).unwrap());
    assert_eq!(ToHelper::decode(&bytes), Err(Error::InvalidMessage));
}

#[test]
fn a_copy_that_cleared_the_clipboard_has_its_own_notice() {
    let notice = Notice::CopyFailedCleared;
    assert_eq!(notice.text(), "复制失败，剪贴板原内容可能已清空");
    let message = FromHelper::Notice(notice);
    assert_eq!(FromHelper::decode(&message.encode().unwrap()), Ok(message));
}
