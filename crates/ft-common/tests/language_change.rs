//! 04's REQ-442: a change of the language reaches a thread between two pieces of its work. Alone in its process, whose
//! language it changes.

use std::thread;

use ft_common::lang::{current, follow, set, with, Lang, Text};

const HELLO: Text = Text::new("你好", "Hello");

#[test]
fn a_thread_keeps_its_language_until_it_follows() {
    assert_eq!(HELLO.s(), "你好", "Simplified Chinese until something sets another");
    thread::spawn(|| {
        set(Lang::En);
        assert_eq!(HELLO.s(), "Hello", "at once where it is set");
    })
    .join()
    .unwrap();
    assert_eq!((HELLO.s(), current()), ("你好", Lang::Zh), "half a sentence cannot change under this thread");
    assert_eq!(thread::spawn(|| HELLO.s()).join().unwrap(), "Hello", "a new thread starts in it");
    follow();
    assert_eq!(HELLO.s(), "Hello");
    assert_eq!(with(Lang::Zh, || HELLO.s()), "你好");
    assert_eq!(HELLO.s(), "Hello", "`with` leaves what was before it");
}
