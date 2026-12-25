//! What a script can do, and everything it cannot.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use au_script::{Host, Limit, Limits, Script, Stop};

/// Every call is `[name of an exported function, argument]`.
const PRELUDE: &str = r#"ask => {
  globalThis.host = question => JSON.parse(ask(JSON.stringify(question)));
  return script => async text => {
    const [name, value] = JSON.parse(text);
    return JSON.stringify(await script[name](value)) ?? "null";
  };
}"#;

struct Echo(Arc<Mutex<Vec<String>>>);

impl Host for Echo {
    fn ask(&mut self, question: &str) -> String {
        self.0.lock().unwrap().push(question.to_owned());
        if question.contains("slow") {
            std::thread::sleep(Duration::from_millis(200));
        }
        format!("{{\"heard\":{question}}}")
    }
}

fn start(limits: Limits, main: &str) -> Result<Script, Stop> {
    Script::start(limits, PRELUDE, main, ())
}

fn run(main: &str) -> Result<String, Stop> {
    start(Limits::WIDGET, &format!("export default {{ run() {{ {main} }} }}"))?.call(r#"["run"]"#)
}

#[test]
fn a_script_answers_and_remembers() {
    let main = r#"
      let count = 0;
      export default {
        add: ({ a, b }) => a + b,
        count: () => ++count,
        later: async () => { await null; return "やなぎなぎ"; },
      }"#;
    let mut script = start(Limits::PLUGIN, main).unwrap();
    assert_eq!(script.call(r#"["add",{"a":20,"b":22}]"#).unwrap(), "42");
    script.call(r#"["count"]"#).unwrap();
    assert_eq!(script.call(r#"["count"]"#).unwrap(), "2");
    assert_eq!(script.call(r#"["later"]"#).unwrap(), "\"やなぎなぎ\"");
}

#[test]
fn it_asks_its_host_and_waiting_costs_nothing() {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let main = "export default { run: () => host('slow').heard }";
    let mut script = Script::start(Limits::WIDGET, PRELUDE, main, Echo(heard.clone())).unwrap();
    // Four times as long as it may work.
    assert_eq!(script.call(r#"["run"]"#).unwrap(), "\"slow\"");
    assert_eq!(*heard.lock().unwrap(), ["\"slow\""]);
}

#[test]
fn an_error_says_where_and_harms_nobody() {
    let main = "export default {\n  bad() { throw new Error('no song') },\n  odd() { throw 7 },\n  good: () => 1 }";
    let mut script = start(Limits::WIDGET, main).unwrap();
    let Err(Stop::Failed(message)) = script.call(r#"["bad"]"#) else {
        panic!("it should have failed");
    };
    assert!(
        message.starts_with("no song\n") && message.contains("main.js:2"),
        "{message}"
    );
    assert!(matches!(script.call(r#"["odd"]"#), Err(Stop::Failed(_))));
    assert_eq!(script.call(r#"["good"]"#).unwrap(), "1");

    let Err(Stop::Failed(message)) = start(Limits::WIDGET, "export default {\n  oops oops }") else {
        panic!("that is no JavaScript");
    };
    assert!(message.contains("main.js:2"), "{message}");
}

#[test]
fn every_limit_ends_only_the_one_who_breaks_it() {
    let mut other = start(Limits::WIDGET, "export default { run: () => 'here' }").unwrap();
    let loops = "export default { run() { for (;;); } }";

    let quick = Limits {
        time_ms: 60,
        work: u64::MAX / 2,
        ..Limits::WIDGET
    };
    let mut script = start(quick, loops).unwrap();
    let begun = Instant::now();
    assert_eq!(script.call(r#"["run"]"#), Err(Stop::Killed(Limit::Time)));
    assert!(begun.elapsed() < Duration::from_millis(500), "{:?}", begun.elapsed());
    assert!(!script.is_alive());
    assert_eq!(
        script.call(r#"["run"]"#),
        Err(Stop::Killed(Limit::Crash)),
        "it does not come back"
    );

    let patient = Limits {
        time_ms: 60_000,
        ..Limits::WIDGET
    };
    assert_eq!(
        start(patient, loops).unwrap().call(r#"["run"]"#),
        Err(Stop::Killed(Limit::Work))
    );

    let hungry = "export default { run() { const all = []; for (;;) all.push(new Uint8Array(1 << 20).fill(1)); } }";
    let plenty = Limits {
        memory: 16 << 20,
        ..Limits::PLUGIN
    };
    assert_eq!(
        start(plenty, hungry).unwrap().call(r#"["run"]"#),
        Err(Stop::Killed(Limit::Memory))
    );
    let words = "export default { run() { let text = 'ab'; for (;;) text += text; } }";
    assert!(start(plenty, words).unwrap().call(r#"["run"]"#).is_err());

    // Deep recursion is an ordinary error of JavaScript.
    let deep = "export default { run() { const down = () => 1 + down(); return down(); } }";
    assert!(start(patient, deep).unwrap().call(r#"["run"]"#).is_err());

    // Also while it is loaded.
    assert!(matches!(
        start(Limits::WIDGET, "for (;;); export default 1"),
        Err(Stop::Killed(_))
    ));

    assert_eq!(other.call(r#"["run"]"#).unwrap(), "\"here\"");
}

/// Known ways out. Each has to end in an error or in nothing.
#[test]
fn there_is_no_way_out() {
    let nothing = [
        "return typeof fetch + typeof require + typeof process + typeof os + typeof std",
        "return typeof XMLHttpRequest + typeof WebSocket + typeof Deno + typeof Bun + typeof scriptArgs",
        "return typeof eval + typeof Function + typeof WebAssembly + typeof Reflect + typeof SharedArrayBuffer",
        "return typeof setTimeout + typeof print + typeof load + typeof loadFile + typeof loadScript",
    ];
    for main in nothing {
        let said = run(main).unwrap();
        assert!(
            said.trim_matches('"').replace("undefined", "").is_empty(),
            "{main}: {said}"
        );
    }
    let errors = [
        "return (() => {}).constructor('return 1')()",
        "return (async () => {}).constructor('return 1')()",
        "return (function* () {}).constructor('return 1')()",
        "return (async function* () {}).constructor('return 1')()",
        "return [].at.constructor('return globalThis')()",
        "return Object.getPrototypeOf(function () {}).constructor('return 1')()",
        "return globalThis.eval('1')",
        "return (0, eval)('1')",
        "Object.defineProperty(globalThis, 'eval', { value: 1 })",
        "delete globalThis.Function; return new Function('return 1')()",
        "return new (class extends Function {})('return 1')()",
        "return import('fs')",
        "return import('main.js/../../secret.js')",
        "return import.meta.dirname.length",
        "const a = {}; a.a = a; return a",
        "return { get x() { throw new Error('a') } }",
        "return new Proxy({}, { ownKeys() { throw new Error('a') } })",
        "return 1n",
    ];
    for main in errors {
        assert!(run(main).is_err(), "{main} should not work");
    }
    // What is changed in one instance is not changed in another.
    run("Object.prototype.toJSON = () => 'mine'; Array.prototype.push = null; JSON.parse = null; return 1").unwrap();
    assert_eq!(run("return { a: [1] }").unwrap(), r#"{"a":[1]}"#);
}

#[test]
fn a_big_page_of_json_is_read() {
    let big = format!(
        "[{}]",
        vec![r#"{"title":"A song","artists":["Someone"],"n":12345}"#; 20_000].join(",")
    );
    let mut script = start(Limits::PLUGIN, "export default { len: list => list.length }").unwrap();
    let begun = Instant::now();
    assert_eq!(script.call(&format!("[\"len\",{big}]")).unwrap(), "20000");
    eprintln!("{} KiB took {:?}", big.len() / 1024, begun.elapsed());
}

#[test]
fn many_live_side_by_side() {
    let begun = Instant::now();
    let work = |n: usize| {
        std::thread::spawn(move || {
            let mut script = start(Limits::WIDGET, "export default { run: n => n * 2 }").unwrap();
            (0..50).all(|_| script.call(&format!("[\"run\",{n}]")).unwrap() == (n * 2).to_string())
        })
    };
    let all: Vec<_> = (0..12).map(work).collect();
    assert!(all.into_iter().all(|one| one.join().unwrap()));
    eprintln!("12 scripts with 50 calls each took {:?}", begun.elapsed());
}
