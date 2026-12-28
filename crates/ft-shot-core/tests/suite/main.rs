//! One integration binary. Run a group with `cargo test -p ft-shot-core --test suite wire::`.
//! Tests with a process-wide allocator keep their own binaries.

mod annotate;
mod annotate_prefs;
mod boxes;
mod detect;
mod language;
mod layers;
mod loupe;
mod ocr;
mod ocr_page;
mod output;
mod pin;
mod record;
mod record_input;
mod region;
mod save_context;
mod settings;
mod source;
mod source_dib;
mod watch;
mod wire;
