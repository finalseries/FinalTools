//! The components and events as they are on the wire. A plug-in built once is never built again for a newer FinalTools, so
//! the lines of `released.jsonl` are what every later host reads and writes: lines are added, none is changed or taken out.
//! A line that no longer passes means that plug-ins people have would stop working.

use ft_plugin_core::ui::{Event, Kind, Node, Tree};
use serde_json::Value;

const LINES: &str = include_str!("released.jsonl");

#[test]
fn every_component_and_event_is_still_read_and_written_as_it_was() {
    for line in LINES.lines() {
        let was: Value = serde_json::from_str(line).unwrap();
        let now = if let Some(event) = was.get("event") {
            let event: Event = serde_json::from_value(event.clone()).unwrap_or_else(|e| panic!("{line}: {e}"));
            serde_json::json!({ "event": event })
        } else {
            let root: Node = serde_json::from_value(was.clone()).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_ne!(root.kind, Kind::Unknown, "{line}");
            assert_eq!(Tree { root: root.clone() }.check(), Ok(()), "{line}");
            serde_json::to_value(root).unwrap()
        };
        // A field added since, which the line does not have, is one an older plug-in does not send.
        assert!(holds(&now, &was), "{line}\nis now\n{now}");
    }
}

/// Whether everything in `was` is in `now` as it was.
fn holds(now: &Value, was: &Value) -> bool {
    match (now, was) {
        (Value::Object(now), Value::Object(was)) => was.iter().all(|(k, v)| now.get(k).is_some_and(|n| holds(n, v))),
        (Value::Array(now), Value::Array(was)) => now.len() == was.len() && now.iter().zip(was).all(|(n, w)| holds(n, w)),
        _ => now == was,
    }
}

/// A new kind or event has a line of its own from the start.
#[test]
fn every_component_and_event_has_a_line() {
    let source = include_str!("../src/ui.rs").replace("\r\n", "\n");
    for (of, least) in [("pub enum Kind {", 19), ("pub enum Event {", 13)] {
        let body = source.split_once(of).unwrap().1.split_once("\n}").unwrap().0;
        // A variant is a line of one step in that begins with a capital.
        let names = body.lines().filter_map(|l| l.strip_prefix("    ")).filter(|l| l.starts_with(|c: char| c.is_ascii_uppercase()));
        let names: Vec<&str> = names.filter_map(|l| l.split([' ', ',', '(']).next()).filter(|v| *v != "Unknown").collect();
        assert!(names.len() >= least, "{names:?}");
        for name in names {
            let mut snake = String::new();
            for (i, c) in name.char_indices() {
                if c.is_ascii_uppercase() && i > 0 {
                    snake.push('_');
                }
                snake.push(c.to_ascii_lowercase());
            }
            // Of its own: one inside another component says nothing when that line is about the other.
            let found = LINES.lines().any(|l| {
                let line: Value = serde_json::from_str(l).unwrap();
                let own = if of.contains("Event") { line.get("event") } else { Some(&line) };
                // A talk is nothing without the parts it names, so its line is a list and the column that ends with it.
                let own = if snake == "chat" { own.and_then(|o| o.get("children")?.as_array()?.last()?.get("children")?.as_array()?.last()) } else { own };
                // So is a ticket's: the column that ends with it.
                let own = if snake == "ticket" { own.and_then(|o| o.get("children")?.as_array()?.last()) } else { own };
                own.and_then(|o| o.get("kind")) == Some(&Value::from(snake.as_str()))
            });
            assert!(found, "{name} has no line in released.jsonl");
        }
    }
}

const SETTINGS: &str = include_str!("released-settings.jsonl");

/// The rows of a page of settings and what is set in them, on the same terms.
#[test]
fn every_row_of_the_settings_is_still_read_and_written_as_it_was() {
    use ft_plugin_core::settings::{Group, Kind, Page, Row, Value as Set};
    for line in SETTINGS.lines() {
        let was: Value = serde_json::from_str(line).unwrap();
        let now = if let Some(value) = was.get("value").filter(|_| was.get("kind").is_none()) {
            let value: Set = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{line}: {e}"));
            serde_json::json!({ "value": value })
        } else {
            let row: Row = serde_json::from_value(was.clone()).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_ne!(row.kind, Kind::Unknown, "{line}");
            let page = Page { images: vec![1], ..Page::new() }.group(Group { rows: vec![row.clone()], ..Group::new() }).page("p", "P", vec![]);
            assert_eq!(page.check(1), Ok(()), "{line}");
            serde_json::to_value(row).unwrap()
        };
        assert!(holds(&now, &was), "{line}\nis now\n{now}");
    }
    let source = include_str!("../src/settings.rs").replace("\r\n", "\n");
    let body = source.split_once("pub enum Kind {").unwrap().1.split_once("\n}").unwrap().0;
    let names = body.lines().filter_map(|l| l.strip_prefix("    ")).filter(|l| l.starts_with(|c: char| c.is_ascii_uppercase())).filter_map(|l| l.split([' ', ',']).next());
    for name in names.filter(|n| *n != "Unknown") {
        assert!(SETTINGS.contains(&format!(r#""kind":"{}""#, name.to_ascii_lowercase())), "{name} has no line in released-settings.jsonl");
    }
}

const MESSAGES: &str = include_str!("released-messages.jsonl");

/// The messages about being asked, the ones that grew a field for it, and the manifest, on the same terms.
#[test]
fn a_message_is_still_read_and_written_as_it_was() {
    use ft_plugin_core::{manifest, process::ToProcess, protocol};
    fn again<T: serde::Serialize + serde::de::DeserializeOwned>(was: &Value) -> serde_json::Result<Value> {
        serde_json::to_value(serde_json::from_value::<T>(was.clone())?)
    }
    for line in MESSAGES.lines() {
        let whole: Value = serde_json::from_str(line).unwrap();
        let (of, was) = whole.as_object().unwrap().iter().next().unwrap();
        let now = match of.as_str() {
            "to_process" => again::<ToProcess>(was),
            "to_plugin" => again::<protocol::ToPlugin>(was),
            "from_plugin" => again::<protocol::FromPlugin>(was),
            "manifest" => manifest::decode(&was.to_string()).map_err(|e| panic!("{line}: {e}")).and_then(|p| serde_json::to_value(p.to_manifest())),
            other => panic!("{other}"),
        };
        let now = now.unwrap_or_else(|e| panic!("{line}: {e}"));
        assert!(holds(&now, was), "{line}\nis now\n{now}");
    }
}

/// What a FinalTools and a plug-in from before the questions made of what is new: read with the fields they had.
#[test]
fn one_from_before_the_questions_reads_what_is_new_as_what_it_knew() {
    use ft_plugin_core::process::{AskFrom, ToProcess};
    use ft_plugin_core::protocol::ToPlugin;
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Older {
        Hello { api: u32, dark: bool },
        Open { api: u32 },
    }
    let older = |message: Value| serde_json::from_value::<Older>(message);
    let hello = ToProcess::Hello { api: 2, data_dir: "x".into(), dark: true, language: "en".into(), gauges: true, strip: true, blocks: true, hosted: true, stacks: true, six: true, settings: true, moving: true, previews: true, rings: true, answers: true, pastes: true, switches: true, bar: true, host: 7, stays: None };
    assert_eq!(older(serde_json::to_value(hello).unwrap()).unwrap(), Older::Hello { api: 2, dark: true });
    let open = |answer| serde_json::to_value(ToPlugin::Open { api: 2, record: None, app: None, account: None, answer }).unwrap();
    assert_eq!(older(open(Some(3))).unwrap(), Older::Open { api: 2 });
    assert_eq!(open(None), serde_json::json!({ "type": "open", "api": 2 }), "nothing new where there is nothing");
    // Read as a message to the process and then as one to the plug-in, and as neither: the SDK passes it over, and is done with it.
    let question = serde_json::to_value(ToProcess::Ask { ask: 1, text: "x".into(), from: AskFrom::Typed }).unwrap();
    assert!(older(question.clone()).is_err() && serde_json::from_value::<ToPlugin>(question).is_err());
}
