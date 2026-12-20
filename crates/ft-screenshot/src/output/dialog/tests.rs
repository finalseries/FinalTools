use super::*;
use crate::output::tests::Sandbox;

const TIME: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 19,
    hour: 15,
    minute: 30,
    second: 45,
};

fn options(path: &Path) -> SaveOptions {
    SaveOptions {
        save_mode: SaveMode::Ask,
        folder: path.to_str().unwrap().to_owned(),
        format: Format::Png,
        quality: 85,
    }
}

fn image() -> Image<'static> {
    Image {
        width: 1,
        height: 1,
        bgra: &[1, 2, 3, 255],
    }
}

#[test]
fn missing_subfolders_use_the_closest_parent_and_cancel_creates_nothing() {
    let sandbox = Sandbox::new();
    let nested = sandbox.0.join("missing").join("child");
    let settings = options(&nested);
    let result = Destination::choose(&settings, None, Action::Save, TIME, |p| {
        assert_eq!(p.folder, sandbox.0);
        assert_eq!(p.format, Format::Png);
        assert_eq!(p.name, "截圖 20261219-153045.png");
        assert_eq!(
            p.suggestion(Format::Jpeg, false).unwrap().leaf(),
            "截圖 20261219-153045.jpg"
        );
        assert!(p.suggestion(Format::Jpeg, true).is_none());
        Ok(None)
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(Error::Cancelled.notice(), None);
    assert_eq!(sandbox.count(), 0);
}

#[test]
fn previous_folder_beats_settings_and_existing_selection_gets_a_new_name() {
    let sandbox = Sandbox::new();
    let previous = local_folder(&sandbox.0).unwrap();
    let settings = options(&sandbox.0.join("other"));
    let path = sandbox.0.join("a.jpg");
    fs::write(&path, b"keep").unwrap();
    let dest = Destination::choose(&settings, Some(&previous), Action::Save, TIME, |p| {
        assert_eq!(p.folder, sandbox.0);
        Ok(Some(Choice {
            path: path.clone(),
            format: Format::Png,
        }))
    })
    .unwrap();
    let saved = dest.write(image(), &Cancellation::default()).unwrap();
    assert_eq!(saved.folder, previous);
    assert_eq!(
        saved.file_name,
        FileName::try_from("a (2).jpg".to_owned()).unwrap()
    );
    assert_eq!(fs::read(path).unwrap(), b"keep");
    let bytes = fs::read(sandbox.0.join("a (2).jpg")).unwrap();
    assert_eq!(
        image::guess_format(&bytes).unwrap(),
        image::ImageFormat::Jpeg
    );
    assert_eq!(sandbox.count(), 2);
}

#[test]
fn automatic_ignores_previous_and_one_off_save_as_keeps_preferences() {
    let sandbox = Sandbox::new();
    let configured = sandbox.0.join("auto");
    let mut settings = options(&configured);
    settings.save_mode = SaveMode::Automatic;
    settings.format = Format::Jpeg;
    settings.quality = 100;
    let previous = local_folder(&sandbox.0).unwrap();
    let dest = Destination::choose(&settings, Some(&previous), Action::SaveAs, TIME, |p| {
        assert_eq!(p.folder, sandbox.0);
        assert_eq!(p.format, Format::Jpeg);
        Ok(Some(Choice {
            path: sandbox.0.join("x.bmp"),
            format: Format::Png,
        }))
    })
    .unwrap();
    assert_eq!(dest.mode, SaveMode::Ask);
    assert_eq!(dest.name.leaf(), "x.bmp.png");
    let auto =
        Destination::choose(&settings, Some(&previous), Action::Save, TIME, |_| panic!()).unwrap();
    settings.quality = 1;
    assert_eq!(auto.quality, 100);
    let saved = auto.write(image(), &Cancellation::default()).unwrap();
    assert_eq!(saved.folder, local_folder(&configured).unwrap());
    assert!(configured.join("截圖 20261219-153045.jpg").is_file());
    assert_eq!(sandbox.count(), 1);
}

#[test]
fn invalid_or_failed_selection_never_writes_or_changes_location() {
    let sandbox = Sandbox::new();
    let settings = options(&sandbox.0);
    for path in [
        sandbox.0.join("a?.png"),
        PathBuf::from("relative.png"),
        PathBuf::from(r"\\server\share\a.png"),
    ] {
        let result = Destination::choose(&settings, None, Action::Save, TIME, |_| {
            Ok(Some(Choice {
                path,
                format: Format::Jpeg,
            }))
        });
        assert!(matches!(result, Err(Error::Failed(_))));
    }
    let err = Destination::choose(&settings, None, Action::Save, TIME, |_| {
        Err(SaveError::Permission)
    });
    assert_eq!(
        err.err().unwrap().notice(),
        Some(Notice::SaveFailed {
            reason: SaveError::Permission
        })
    );
    let missing = sandbox.0.join("missing");
    let dest = Destination::choose(&settings, None, Action::Save, TIME, |_| {
        Ok(Some(Choice {
            path: missing.join("test"),
            format: Format::Png,
        }))
    })
    .unwrap();
    assert!(matches!(
        dest.write(image(), &Cancellation::default()),
        Err(Error::Failed(_))
    ));
    assert_eq!(sandbox.count(), 0);
}
