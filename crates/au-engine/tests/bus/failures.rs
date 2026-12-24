//! What the user hears when something does not work.

use std::collections::{BTreeSet, VecDeque};
use std::future::ready;
use std::sync::Mutex;

use au_contracts::engine::{EngineApi, NoticeLevel};
use au_contracts::error::{CoreError, ErrorCode};
use au_engine::spine::unfilled;
use serde_json::Value;

use crate::{Kit, at_once, handling, has_text, toggle};

#[test]
fn unfilled_stub_is_a_friendly_notice() {
    let kit = Kit::new();
    let engine = kit.engine(handling(|_, _| ready(unfilled())));
    engine.dispatch(toggle());
    let notice = kit.rt.block_on(engine.next_notice());
    assert_eq!(
        (notice.level, notice.key.as_str()),
        (NoticeLevel::Info, "spine.not-here-yet")
    );
}

#[test]
fn failing_handler_becomes_a_notice() {
    // The contract keeps an example of every code, also of those that will come later.
    let examples = include_str!("../../../au-contracts/tests/golden/error.json");
    let mut examples: Value = serde_json::from_str(examples).unwrap();
    let codes: Vec<ErrorCode> = serde_json::from_value(examples["ErrorCode"].take()).unwrap();

    let kit = Kit::new();
    let failures = Mutex::new(VecDeque::from(codes.clone()));
    let engine = kit.engine(handling(move |_, _| {
        let code = failures.lock().unwrap().pop_front();
        ready(code.map_or(Ok(()), |code| Err(CoreError::new(code, "only for the log"))))
    }));
    let mut keys = BTreeSet::new();
    for code in &codes {
        engine.dispatch(toggle());
        kit.rt.run_until_idle();
        let notice = at_once(engine.next_notice());
        if *code == ErrorCode::Cancelled {
            assert_eq!(notice, None, "that was on purpose");
            continue;
        }
        let notice = notice.unwrap_or_else(|| panic!("nobody hears of {code:?}"));
        assert!(!format!("{notice:?}").contains("only for the log"));
        assert!(has_text(&notice.key), "{} has no text", notice.key);
        keys.insert(notice.key);
    }
    assert!(
        keys.contains("spine.offline") && keys.contains("spine.storage-full"),
        "{keys:?}"
    );
    assert_eq!(keys.len(), codes.len() - 1, "each of them says something else");
}
