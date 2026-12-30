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
        videos: r"C:\Videos",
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
            ends: Vec::new(),
            program: None,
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
        ends: Vec::new(),
        program: None,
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
        assert_eq!(
            FromHelper::decode(&frame(body)),
            Err(Error::InvalidMessage),
            "{body:?}"
        );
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
        ends: Vec::new(),
        program: None,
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
        ends: Vec::new(),
        program: None,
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

#[test]
fn language_messages_round_trip_within_their_limits() {
    let ask = ToHelper::Languages {};
    assert_eq!(ToHelper::decode(&ask.encode().unwrap()), Ok(ask));
    let list = |n: usize, tag: &str, name: &str, english: &str| {
        let one = serde_json::json!({ "tag": tag, "name": name, "english": english });
        frame(
            &serde_json::to_vec(&serde_json::json!({ "type": "languages", "list": vec![one; n] }))
                .unwrap(),
        )
    };
    for bytes in [
        list(0, "ja", "日语", "Japanese"),
        list(64, "ja", "日语", "Japanese"),
        list(1, &"a".repeat(128), &"b".repeat(512), &"c".repeat(512)),
        FromHelper::Languages { list: None }.encode().unwrap(),
    ] {
        let decoded = FromHelper::decode(&bytes).unwrap();
        assert_eq!(FromHelper::decode(&decoded.encode().unwrap()), Ok(decoded));
    }
    for bytes in [
        list(65, "ja", "日语", "Japanese"),
        list(1, "", "日语", "Japanese"),
        list(1, "ja", "", "Japanese"),
        list(1, "ja", "日语", ""),
        list(1, &"a".repeat(129), "日语", "Japanese"),
        list(1, "ja", &"b".repeat(513), "Japanese"),
        list(1, "ja", "日语", &"c".repeat(513)),
        list(1, "ja", "a\nb", "Japanese"),
        frame(br#"{"type":"languages","list":[{"tag":"ja","name":"a","english":"a","text":"secret"}]}"#),
    ] {
        assert_eq!(FromHelper::decode(&bytes), Err(Error::InvalidMessage));
    }
}

#[test]
fn recognition_notices_carry_no_text_and_only_the_limit() {
    for (notice, json) in [
        (
            Notice::OcrLanguageInvalid,
            r#"{"code":"ocr_language_invalid"}"#,
        ),
        (
            Notice::OcrTooLarge { max: 10_000 },
            r#"{"code":"ocr_too_large","args":{"max":10000}}"#,
        ),
        (Notice::OcrTimeout, r#"{"code":"ocr_timeout"}"#),
        (Notice::OcrFailed, r#"{"code":"ocr_failed"}"#),
        (
            Notice::OcrNothingToCopy,
            r#"{"code":"ocr_nothing_to_copy"}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&notice).unwrap(), json);
        assert_eq!(serde_json::from_str::<Notice>(json).unwrap(), notice);
    }
    assert_eq!(
        Notice::OcrTooLarge { max: 10_000 }.text(),
        "图片超过识别上限（最大边长 10000 像素）"
    );
}

#[test]
fn a_failed_pin_names_its_reason_and_nothing_else() {
    for (reason, code, text) in [
        (PinError::NoImage, "no_image", "剪贴板中没有可用的图片"),
        (
            PinError::ClipboardUnreadable,
            "clipboard_unreadable",
            "无法读取剪贴板，请重试",
        ),
        (PinError::Unsupported, "unsupported", "不支持此图片格式"),
        (PinError::Damaged, "damaged", "图片文件已损坏"),
        (PinError::NotFound, "not_found", "找不到图片文件"),
        (PinError::Unreadable, "unreadable", "无法读取图片文件"),
        (
            PinError::PathTooLong,
            "path_too_long",
            "无法打开图片，路径过长",
        ),
        (PinError::WebAddress, "web_address", "不支持从网址打开图片"),
    ] {
        let notice = Notice::PinFailed { reason };
        assert_eq!(notice.text(), text);
        let json = format!(r#"{{"code":"pin_failed","args":{{"reason":"{code}"}}}}"#);
        assert_eq!(serde_json::to_string(&notice).unwrap(), json);
        let message = FromHelper::Notice(notice);
        assert_eq!(FromHelper::decode(&message.encode().unwrap()), Ok(message));
    }
    let reduced = Notice::PinReducedDepth;
    assert_eq!(reduced.text(), "贴图已创建，图片已转换为每通道 8 位");
    for body in [
        br#"{"type":"notice","code":"pin_failed","args":{"reason":"C:\\a.png"}}"#.as_slice(),
        br#"{"type":"notice","code":"pin_failed","args":{"reason":"damaged","path":"a"}}"#,
    ] {
        assert_eq!(FromHelper::decode(&frame(body)), Err(Error::InvalidMessage));
    }
}

/// 15's REQ-1505, SAFE-1505.
#[test]
fn what_was_made_comes_through_whole_and_is_never_printed() {
    let program = Some(ProgramName("Secret 程式".into()));
    // Half of a pair, which a name of Windows can have.
    let file: Vec<u16> = r"C:\私人\Secret".encode_utf16().chain([0xd800]).collect();
    for (kind, length_ms, out) in [
        (Kind::Shot, None, Out::Saved(file.clone())),
        (Kind::LongShot, None, Out::Copied(u32::MAX)),
        (Kind::Film, Some(10_000), Out::Saved(vec![b'a' as u16; 32_767])),
    ] {
        let made = FromHelper::Made(Made {
            kind,
            at: 1_798_675_200_123,
            program: program.clone(),
            length_ms,
            out,
        });
        assert_eq!(FromHelper::decode(&made.encode().unwrap()).as_ref(), Ok(&made));
        let printed = format!("{made:?}");
        assert!(!printed.contains("Secret") && !printed.contains("97"), "{printed}");
    }
    let mut run = ToHelper::Run {
        action: Action::Capture,
        trigger_window: 1,
        settings: Box::new(settings()),
        ends: Vec::new(),
        program,
    };
    assert_eq!(ToHelper::decode(&run.encode().unwrap()).as_ref(), Ok(&run));
    assert!(!format!("{run:?}").contains("Secret"));
    if let ToHelper::Run { program, .. } = &mut run {
        *program = None;
    }
    assert_eq!(ToHelper::decode(&run.encode().unwrap()), Ok(run));
    let more = br#"{"type":"made","kind":"shot","at":1,"program":null,"length_ms":null,"out":{"copied":1},"text":"a"}"#;
    assert_eq!(FromHelper::decode(&frame(more)), Err(Error::InvalidMessage));
}

#[test]
fn a_helper_of_the_version_before_is_a_mismatch() {
    assert_eq!(handshake(VERSION - 1), FromHelper::Mismatch {});
}

/// 15's REQ-1523.
#[test]
fn a_given_picture_comes_through_with_its_path_and_is_never_printed() {
    use ft_shots_core::wire::Source;
    let path: Vec<u16> = r"C:\私人\Secret".encode_utf16().chain([0xd800]).collect();
    let taken = Taken { kind: Kind::Shot, program: Some(ProgramName("Secret".into())) };
    for (source, taken) in [
        (Source::File { path: path.clone() }, None),
        (Source::Pixels { path }, Some(taken)),
        (Source::File { path: vec![0xffff; 32_767] }, None),
    ] {
        let pin = ToHelper::PinPicture { picture: Picture(source), trigger_window: 3, topmost: true, taken };
        assert_eq!(ToHelper::decode(&pin.encode().unwrap()).as_ref(), Ok(&pin));
        let printed = format!("{pin:?}");
        assert!(!printed.contains("Secret") && !printed.contains("65535"), "{printed}");
    }
    let other = br#"{"type":"pin_picture","picture":{"type":"web","path":[1]},"trigger_window":0,"topmost":true,"taken":null}"#;
    assert_eq!(ToHelper::decode(&frame(other)), Err(Error::InvalidMessage));
}
