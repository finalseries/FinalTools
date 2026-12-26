use ft_common::name::{flat, IndexedName};

#[test]
fn flat_matches_the_full_index_for_every_ascii_character() {
    let ascii: String = (0..=127).map(char::from).collect();
    assert_eq!(flat(&ascii), *IndexedName::new(&ascii).flat);
    assert_eq!(flat("A\t\n\u{b}\u{c}\r B"), "ab");
}

#[test]
fn flat_matches_the_full_index_across_scripts_and_lowercase_expansions() {
    for name in ["", "ＡB１２\u{3000}中 Z", "İAİ\u{a0}ß", "aΣB\u{b}K🙂", "e\u{301} F"] {
        assert_eq!(flat(name), *IndexedName::new(name).flat, "{name:?}");
    }
}
