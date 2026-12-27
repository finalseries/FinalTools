use ft_shot_core::{
    notice::{FileName, SaveError},
    output::{LocalTime, NameSource, SaveName},
    settings::Format::{Jpeg, Png},
};

const NOW: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 19,
    hour: 15,
    minute: 30,
    second: 45,
};

#[test]
fn default_name_pads_each_local_calendar_field() {
    let time = LocalTime {
        year: 2027,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
    };
    let name = SaveName::resolve(NameSource::Default(time), Png).unwrap();
    assert_eq!(name.leaf(), "截圖 20270102-030405.png");
    assert_eq!(name.format(), Png);
    // 04's REQ-442: the interface language does not change it.
    let english = ft_common::lang::with(ft_common::lang::Lang::En, || {
        SaveName::resolve(NameSource::Default(time), Png).unwrap()
    });
    assert_eq!(english.leaf(), name.leaf());
}

#[test]
fn only_untouched_suggestions_follow_filter_changes() {
    let initial = SaveName::resolve(NameSource::Default(NOW), Png).unwrap();
    let changed = SaveName::resolve(NameSource::Default(NOW), Jpeg).unwrap();
    assert_eq!(changed.leaf(), "截圖 20261219-153045.jpg");
    assert_eq!(changed.format(), Jpeg);

    let typed = SaveName::resolve(NameSource::Explicit(initial.leaf()), Jpeg).unwrap();
    assert_eq!(typed.leaf(), "截圖 20261219-153045.png");
    assert_eq!(typed.format(), Png);
}

#[test]
fn final_extension_determines_encoding_and_preserves_spelling() {
    for (input, selected, expected, format) in [
        ("a.bmp", Png, "a.bmp.png", Png),
        ("b.jpg", Png, "b.jpg", Jpeg),
        ("c", Png, "c.png", Png),
        ("a.B.JPEG", Png, "a.B.JPEG", Jpeg),
        ("x.png", Jpeg, "x.png", Png),
        ("資料.圖.PnG", Jpeg, "資料.圖.PnG", Png),
        ("a.png.JpG", Png, "a.png.JpG", Jpeg),
        ("photo.png.bak", Jpeg, "photo.png.bak.jpg", Jpeg),
        ("jpg", Jpeg, "jpg.jpg", Jpeg),
    ] {
        let name = SaveName::resolve(NameSource::Explicit(input), selected).unwrap();
        assert_eq!(name.leaf(), expected);
        assert_eq!(name.format(), format);
        assert!(FileName::try_from(name.leaf().to_owned()).is_ok());
    }
}

#[test]
fn leading_dot_alone_does_not_separate_an_extension() {
    for (input, selected, expected, second) in [
        (".png", Jpeg, ".png.jpg", ".png (2).jpg"),
        (".jpg", Png, ".jpg.png", ".jpg (2).png"),
        (".jpeg", Png, ".jpeg.png", ".jpeg (2).png"),
    ] {
        let name = SaveName::resolve(NameSource::Explicit(input), selected).unwrap();
        assert_eq!(name.leaf(), expected);
        assert_eq!(name.format(), selected);
        assert_eq!(name.candidates().nth(1).unwrap(), second);
    }
    let named = SaveName::resolve(NameSource::Explicit(".photo.PNG"), Jpeg).unwrap();
    assert_eq!(named.format(), Png);
    assert_eq!(named.leaf(), ".photo.PNG");
}

#[test]
fn invalid_leaves_are_rejected_before_appending_a_suffix() {
    for input in [
        "",
        ".",
        "..",
        r"..\x.png",
        "a/b.jpg",
        r"C:\x",
        "x:stream",
        "a?",
        "bad\0name",
        "NUL",
        "con.png",
        "LPT1.bmp",
        "x.",
        "x ",
    ] {
        assert!(
            SaveName::resolve(NameSource::Explicit(input), Png).is_err(),
            "{input:?}"
        );
    }
}

#[test]
fn same_second_saves_start_with_the_same_ordered_candidates() {
    let first = SaveName::resolve(NameSource::Default(NOW), Png).unwrap();
    let second = SaveName::resolve(NameSource::Default(NOW), Png).unwrap();
    let mut occupied = std::collections::HashSet::new();
    let mut reserve = |name: &SaveName| {
        name.candidates()
            .find(|leaf| occupied.insert(leaf.clone()))
            .unwrap()
    };
    assert_eq!(reserve(&first), "截圖 20261219-153045.png");
    assert_eq!(reserve(&second), "截圖 20261219-153045 (2).png");
    assert_eq!(reserve(&first), "截圖 20261219-153045 (3).png");
}

#[test]
fn numbering_preserves_the_entire_stem_and_final_extension() {
    let name = SaveName::resolve(NameSource::Explicit("圖.a (2).JpEg"), Png).unwrap();
    let mut names = name.candidates();
    assert_eq!(names.next().unwrap(), "圖.a (2).JpEg");
    assert_eq!(names.next().unwrap(), "圖.a (2) (2).JpEg");
    assert_eq!(names.nth(7).unwrap(), "圖.a (2) (10).JpEg");
    assert!(FileName::try_from(names.next().unwrap()).is_ok());
}

#[test]
fn jpeg_limit_applies_to_either_dimension_after_format_resolution() {
    let jpeg = SaveName::resolve(NameSource::Explicit("wide.jpeg"), Png).unwrap();
    let png = SaveName::resolve(NameSource::Explicit("wide.png"), Jpeg).unwrap();
    assert_eq!(jpeg.check_size(65_535, 65_535), Ok(()));
    for side in [65_536, 70_000, u32::MAX] {
        for (width, height) in [(side, 1), (1, side)] {
            assert_eq!(jpeg.check_size(width, height), Err(SaveError::JpegSize));
            assert_eq!(png.check_size(width, height), Ok(()));
        }
    }
}
