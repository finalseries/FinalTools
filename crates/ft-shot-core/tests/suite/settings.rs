use ft_shot_core::{notice::HostNotice, settings::*};
use serde_json::{json, Value};

const CTX: Context<'static> = Context {
    pictures: r"C:\图片",
    videos: r"C:\Videos",
    installed: &|s| s == "zh-Hans",
};

#[test]
fn every_setting_has_an_independent_default_validation_and_reset() {
    let empty = Document::read(None).unwrap();
    let defaults = Settings::defaults(&CTX);
    assert_eq!(empty.effective(&CTX), (defaults.clone(), vec![]));
    let mut seen = Vec::new();
    for (key, default, valid, invalid) in [
        (Key::CaptureKey, json!(null), json!("Ctrl+1"), json!(false)),
        (Key::OcrKey, json!(null), json!("Ctrl+2"), json!(0)),
        (Key::ClipboardKey, json!(null), json!("Ctrl+3"), json!({})),
        (Key::FileKey, json!(null), json!("Ctrl+4"), json!([])),
        (Key::ToggleKey, json!(null), json!("Ctrl+5"), json!(true)),
        (Key::CloseKey, json!(null), json!("Ctrl+6"), json!(8)),
        (Key::Selection, json!("toolbar"), json!("pin"), json!("print")),
        (Key::HidePins, json!(false), json!(true), json!(1)),
        (Key::SaveMode, json!("ask"), json!("automatic"), json!(null)),
        (Key::Folder, json!(CTX.pictures), json!(r"Z:\不存在"), json!("")),
        (Key::Format, json!("png"), json!("jpeg"), json!("webp")),
        (Key::Quality, json!(85), json!(100), json!(101)),
        (Key::Topmost, json!(true), json!(false), json!("false")),
        (Key::Loupe, json!(true), json!(false), json!(0)),
        (Key::ColorFormat, json!("hex"), json!("numbers"), json!("hsl")),
        (Key::DetectWindows, json!(true), json!(false), json!(null)),
        (Key::DetectControls, json!(true), json!(false), json!("yes")),
        (Key::Language, json!(null), json!("zh-Hans"), json!("removed")),
        (Key::OcrLayout, json!("lines"), json!("table"), json!("columns")),
        (Key::OcrCopy, json!(false), json!(true), json!(null)),
        (Key::OcrPicture, json!(true), json!(false), json!(1)),
        (Key::OcrMarks, json!(false), json!(true), json!("yes")),
        (Key::OcrSize, json!("normal"), json!("huge"), json!(120)),
        (Key::RecordSystem, json!(true), json!(false), json!(null)),
        (Key::RecordMicrophone, json!(false), json!(true), json!("on")),
        (Key::RecordKeys, json!(true), json!(false), json!("all")),
        (Key::RecordShown, json!("shortcuts"), json!("all"), json!(true)),
        (Key::RecordPointer, json!(true), json!(false), json!(2)),
        (Key::RecordRate, json!("thirty"), json!("sixty"), json!(30)),
        (Key::RecordFolder, json!(CTX.videos), json!(r"Z:\不存在"), json!("")),
    ] {
        seen.push(key);
        let name = key.name();
        assert_eq!(serde_json::to_value(&defaults).unwrap()[name], default);
        let file = json!({"v":1,"data":{(name):invalid}}).to_string();
        let doc = Document::read(Some(&file)).unwrap();
        assert_eq!(doc.effective(&CTX), (defaults.clone(), vec![key]));
        assert_eq!(doc.edit(key, &invalid, &CTX), Err(Error::Invalid(key)));
        assert!(HostNotice::Invalid(key).text().contains(key.label()));
        let changed = empty.edit(key, &valid, &CTX).unwrap();
        let doc = Document::read(Some(&changed)).unwrap();
        let (snapshot, errors) = doc.effective(&CTX);
        assert!(errors.is_empty());
        assert_eq!(serde_json::to_value(snapshot).unwrap()[name], valid);
        assert_eq!(
            doc.reset(key, &CTX).unwrap(),
            format!(r#"{{"v":1,"data":{{"{name}":{default}}}}}"#)
        );
    }
    assert_eq!(seen, Key::ALL);
}

#[test]
fn ranges_and_language_availability() {
    for n in [json!(0), json!(-1), json!(1.5), json!(256), json!("85")] {
        assert!(Key::Quality.check(&n, &CTX).is_err());
    }
    for (key, value) in [
        (Key::Quality, json!(1)),
        (Key::Selection, json!("copy")),
        (Key::Selection, json!("save")),
        (Key::ColorFormat, json!("rgb")),
    ] {
        key.check(&value, &CTX).unwrap();
    }
    let file = Document::read(None)
        .unwrap()
        .edit(Key::Language, &json!("zh-Hans"), &CTX)
        .unwrap();
    let doc = Document::read(Some(&file)).unwrap();
    let removed = Context {
        installed: &|_| false,
        ..CTX
    };
    assert_eq!(
        doc.effective(&removed),
        (Settings::defaults(&removed), vec![Key::Language])
    );
    assert_eq!(doc.effective(&CTX).0.language.as_deref(), Some("zh-Hans"));
}

#[test]
fn syntax_only_for_local_network_and_extended_paths() {
    for path in [
        r"C:\",
        "D:/pictures/2026/",
        r"D:\pictures/2026",
        "//server/share/folder",
        r"\\server/share\folder/",
        r"z:\脱机\图片\",
        r"\\server\share",
        r"\\?\X:\路径",
        r"\\?\UNC\server\share\dir",
        r"\\?\unc\a\b\",
        r"C:\LPT10\COM0",
    ] {
        assert!(valid_folder(path), "{path}");
    }
    for path in [
        "",
        r"C:foo",
        r"\root",
        r"\\",
        r"\\server",
        r"\\?\foo",
        r"\\?\C:/folder",
        r"\\?\C:\a/b",
        r"\\?\UNC\server\share/dir",
        "//?/C:/folder",
        "C:/a/../dir",
        "//server/share/NUL.txt",
        r"C:\.",
        r"C:\..\x",
        r"Z:\abc.\x",
        r"C:\bad ",
        r"C:\cOn.txt",
        r"C:\com1 .png",
        r"\\x\share\LPT9",
        r"C:\PRN",
        r"C:\AUX",
        r"C:\nul.x",
        r"\\?\X:\COM¹",
        r"\\.\pipe\foo",
        r"\\?\UNC\x",
        r"C:\\a",
        r"猫:\目录",
    ] {
        assert!(!valid_folder(path), "{path}");
    }
    for c in "<>:\"|?*\0\r\n".chars() {
        assert!(!valid_folder(&format!(r"D:\a{c}b")));
    }
}

#[test]
fn editing_one_token_keeps_all_other_bytes_even_escaped_keys_and_large_numbers() {
    let source = r#" { "v":1, "data": { "quality": 1e999, "format": ["png"], "\u006coup\u0065" : true , "x":true }, "future": "🚀" } "#;
    let doc = Document::read(Some(source)).unwrap();
    assert_eq!(doc.effective(&CTX).1, [Key::Format, Key::Quality]);
    assert_eq!(
        doc.edit(Key::Loupe, &json!(false), &CTX).unwrap(),
        source.replacen("true", "false", 1)
    );
    assert_eq!(
        doc.reset(Key::Format, &CTX).unwrap(),
        source.replace(r#"["png"]"#, r#""png""#)
    );
    for bad in ["{", "[]", r#"{"v":2,"data":{}}"#, r#"{"v":1,"data":[]}"#] {
        assert!(Document::read(Some(bad)).is_err());
    }
}

#[test]
fn random_edits_preserve_unrelated_bytes() {
    let mut seed = 91_u64;
    for _ in 0..1024 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let noise = json!([seed,{"quality":[null,"},\"\\中"]},seed%17]);
        let prefix = format!("{{\n \"ext\": {noise}, \"v\":1,\t\"data\":{{\"format\": {seed}, \"quality\" : ");
        let suffix = format!(", \"unknown\": {noise}  }} \n}} ");
        let file = format!("{prefix}{noise}{suffix}");
        let doc = Document::read(Some(&file)).unwrap();
        let quality = Value::from(seed % 100 + 1);
        let out = doc.edit(Key::Quality, &quality, &CTX).unwrap();
        assert_eq!(out, format!("{prefix}{quality}{suffix}"));
        let doc = Document::read(Some(&out)).unwrap();
        assert_eq!(doc.effective(&CTX).1, [Key::Format]);
        let inserted = doc.reset(Key::Language, &CTX).unwrap();
        assert_eq!(inserted, out.replace("  } \n}", "  ,\"language\":null} \n}"));
    }
}

#[test]
fn import_replaces_known_fields_preserving_local_extensions() {
    let ctx = Context { pictures: r"C:\Pictures", videos: r"C:\Videos", installed: &|_| true };
    let mut next = Settings::defaults(&ctx);
    next.quality = 71;
    next.language = Some("zh-Hans".into());
    let source = r#"{"v":1,"data":{"quality":"bad","future":[  7 ]},"outside": 1}"#;
    let merged = next.merge_into(Some(source), &ctx).unwrap();
    assert!(merged.contains(r#""future":[  7 ]"#) && merged.contains(r#""outside": 1"#));
    for source in [Some(merged.as_str()), Some("{"), None] {
        let text = next.merge_into(source, &ctx).unwrap();
        assert_eq!(Document::read(Some(&text)).unwrap().effective(&ctx), (next.clone(), vec![]));
        for key in Key::ALL {
            assert!(text.contains(key.name()));
        }
    }
}

#[test]
fn a_backup_from_before_the_result_settings_still_imports() {
    let ctx = Context { pictures: r"C:\Pictures", videos: r"C:\Videos", installed: &|_| true };
    let mut stored = Settings::defaults(&ctx);
    stored.set_recognition(ft_shot_core::ocr::Recognition {
        layout: ft_shot_core::ocr::Layout::Table,
        copy: true,
        ..Default::default()
    });
    let mut data = serde_json::to_value(&stored).unwrap();
    assert_eq!(Settings::from_backup(&data.to_string(), &ctx).unwrap(), stored);
    for key in Settings::RECOGNITION.into_iter().filter(|key| *key != Key::Language) {
        data.as_object_mut().unwrap().remove(key.name());
    }
    assert_eq!(Settings::from_backup(&data.to_string(), &ctx), Ok(Settings::defaults(&ctx)));
    // Then the recordings came.
    for key in Settings::SWITCHES.into_iter().chain([Key::RecordShown, Key::RecordRate, Key::RecordFolder]) {
        data.as_object_mut().unwrap().remove(key.name());
    }
    assert_eq!(Settings::from_backup(&data.to_string(), &ctx), Ok(Settings::defaults(&ctx)));
    data.as_object_mut().unwrap().remove(Key::DetectControls.name());
    assert_eq!(Settings::from_backup(&data.to_string(), &ctx), Ok(Settings::defaults(&ctx)));
    data.as_object_mut().unwrap().remove("language");
    assert_eq!(Settings::from_backup(&data.to_string(), &ctx), Err(Error::Invalid(Key::Language)));
}
