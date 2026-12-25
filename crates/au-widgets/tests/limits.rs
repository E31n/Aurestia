//! What a script widget cannot do, and that nobody else notices when it tries.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod rig;

use au_contracts::widget::{Block, WidgetState};
use serde_json::json;

use self::rig::{ID, Rig};

#[test]
fn every_script_row_of_the_limits_table() {
    let mut rig = Rig::new(None);
    rig.install(
        "dev.example.good",
        "let n = 0; export default { render: () => text(++n) }",
        &[],
    );
    for (body, reasons) in [
        ("for (;;) ;", ["too long", "too much at once"]),
        (
            "const all = []; for (;;) all.push(new Uint8Array(1 << 20));",
            ["memory", "memory"],
        ),
        ("let s = 'x'; for (;;) s += s;", ["memory", "too long"]),
        (
            "const down = () => 1 + down(); return down()",
            ["call stack", "itself too often"],
        ),
        (
            "const more = async () => { await null; return more() }; await more()",
            ["too long", "too much"],
        ),
    ] {
        rig.install(ID, &format!("export default {{ async render() {{ {body} }} }}"), &[]);
        rig.mount("bad", ID, json!({}));
        let problems = rig.problems("bad");
        assert!(
            problems.len() == 1
                && reasons
                    .iter()
                    .any(|reason| problems[0].message.to_lowercase().contains(reason)),
            "{body}: {problems:?}"
        );
        rig.host.remove(ID);
        rig.mount("good", "dev.example.good", json!({}));
    }
    assert_eq!(rig.text("good"), "5", "the neighbour went on with the script it had");
}

#[test]
fn three_kills_in_a_minute_suspend_it() {
    let mut rig = Rig::new(None);
    let main = "export default { render(ctx) { if (ctx.config.bad) for (;;) ; return text('good') } }";
    rig.install(ID, main, &[]);
    rig.mount("a", ID, json!({}));
    for _ in 0..3 {
        assert!(matches!(
            rig.host.widgets().borrow().installed[0].state,
            WidgetState::Ready
        ));
        rig.mount("a", ID, json!({"bad":true}));
        assert_eq!(rig.text("a"), "good", "the last good picture stays");
    }
    assert!(matches!(
        rig.host.widgets().borrow().installed[0].state,
        WidgetState::Suspended { .. }
    ));
}

#[test]
fn a_frame_that_is_too_big_is_cut() {
    let mut rig = Rig::new(None);
    let main = "export default { render: () => column(Array.from({ length: 400 }, () => text('x'.repeat(600)))) }";
    rig.install(ID, main, &[]);
    rig.mount("a", ID, json!({}));
    let Block::Column { children, .. } = rig.root("a").block else {
        panic!("a column: {:?}", rig.problems("a"))
    };
    assert_eq!((children.len(), rig.problems("a").len()), (299, 1));

    for (tree, message) in [
        (
            "let deep = text('end'); for (let i = 0; i < 500; i++) deep = { kind: 'column', children: [deep] }; return deep",
            "deeply",
        ),
        ("return text('x'.repeat(3 << 20))", "too much"),
        (
            "const loop = { kind: 'column' }; loop.children = [loop]; return loop",
            "circular",
        ),
    ] {
        rig.install(ID, &format!("export default {{ render() {{ {tree} }} }}"), &[]);
        rig.mount("b", ID, json!({}));
        let problems = rig.problems("b");
        assert!(
            problems.iter().any(|p| p.message.contains(message)),
            "{message}: {problems:?}"
        );
        rig.host.remove(ID);
    }
}

/// Each of these gives something only when it got further than it should.
const TRICKS: [&str; 46] = [
    "eval('1')",
    "(0, eval)('1')",
    "Function('return 1')()",
    "new Function('return 1')()",
    "(() => {}).constructor('return 1')()",
    "(async () => {}).constructor('return 1')()",
    "(function* () {}).constructor('return 1')().next()",
    "(async function* () {}).constructor('return 1')()",
    "[].constructor.constructor('return 1')()",
    "''.constructor.constructor('return 1')()",
    "ctx.constructor.constructor('return 1')()",
    "ctx.do.constructor('return 1')()",
    "ctx.net.get.constructor('return 1')()",
    "ctx.storage.set.constructor('return 1')()",
    "text.constructor('return 1')()",
    "Object.getPrototypeOf(() => {}).constructor('return 1')()",
    "Object.getPrototypeOf(async () => {}).constructor('return 1')()",
    "Date.constructor('return 1')()",
    "Object.getOwnPropertyDescriptor(Object.getPrototypeOf(ctx.do), 'constructor').value('return 1')()",
    "Object.defineProperty(Object.getPrototypeOf(() => {}), 'constructor', { value: 1 })",
    "Object.defineProperty(globalThis, 'eval', { value: 1 })",
    "Object.defineProperty(globalThis, 'performance', { value: 1 })",
    "class extends Function {}",
    "Reflect.construct(Object, [])",
    "WebAssembly.Module",
    "new SharedArrayBuffer(8)",
    "new WeakRef({}).deref()",
    "new FinalizationRegistry(() => {})",
    "ask('{}')",
    "globalThis.ask",
    "globalThis.host",
    "require('fs')",
    "process.env",
    "Deno.env",
    "std.getenv('PATH')",
    "os.now()",
    "window.location",
    "document.cookie",
    "fetch('https://example.com')",
    "new XMLHttpRequest()",
    "new Worker('x.js')",
    "setTimeout(() => {}, 0)",
    "setInterval(() => {}, 0)",
    "await import('fs')",
    "await import('./other.js')",
    "arguments.callee.caller.arguments[0]",
];

#[test]
fn escape_attempts_reach_nothing() {
    let mut rig = Rig::new(None);
    for trick in TRICKS {
        let main = format!(
            "export default {{ render: async function (ctx) {{ let got; try {{ got = {trick}; }} catch {{ }} return text(typeof got) }} }}"
        );
        assert_eq!(rig.say(&main, &[]), "undefined", "{trick}");
    }
}

#[test]
fn what_it_spoils_is_only_its_own() {
    let mut rig = Rig::new(None);
    let good =
        "export default { render: ctx => column([text([1, 2].map(n => n + 1).join()), ctx.size.w > 0 && text('ok')]) }";
    rig.install("dev.example.good", good, &[]);
    for spoil in [
        "Object.prototype.kind = 'button'; Object.prototype.press = 'x'",
        "Array.prototype.map = Array.prototype.flat = Array.prototype.filter = () => { throw 1 }",
        "JSON.stringify = JSON.parse = () => 'no'",
        "Object.prototype.toJSON = () => 'no'",
        "Object.freeze = Object.keys = Object.assign = () => 7",
        "globalThis.text = globalThis.column = globalThis.Date = null",
        "Object.defineProperty(Object.prototype, 'values', { get() { throw 1 }, set() {} })",
        "Promise.prototype.then = () => { throw 1 }",
        "Object.defineProperty(Object.prototype, 'then', { get() { for (;;) ; } })",
        "Symbol.prototype[Symbol.toPrimitive] = null; Array.prototype[Symbol.iterator] = null",
    ] {
        let main = format!(
            "{spoil}; export default {{ render: () => ({{ kind: 'space' }}), onPress(id, ctx) {{ ctx.do('playback.next') }} }}"
        );
        rig.install(ID, &main, &["do:app"]);
        rig.mount("bad", ID, json!({}));
        let _ = rig.host.press("bad", "x");
        assert!(rig.drain().is_empty(), "{spoil}");
        rig.mount("good", "dev.example.good", json!({}));
        assert_eq!(rig.problems("good"), [], "{spoil}");
        let Block::Column { children, .. } = rig.root("good").block else {
            panic!("a column")
        };
        assert_eq!(children.len(), 2);
        rig.host.remove(ID);
    }
    // Getters and proxies run inside the limits as well.
    for tree in [
        "({ get kind() { for (;;) ; } })",
        "new Proxy({}, { ownKeys() { for (;;) ; } })",
        "new Proxy({ kind: 'text' }, { get: (_, key) => key === 'toJSON' ? undefined : '\u{0}'.repeat(1 << 24) })",
        "({ kind: 'text', value: Symbol('x') })",
        "({ kind: Symbol('x'), children: 7n })",
    ] {
        rig.install(ID, &format!("export default {{ render: () => {tree} }}"), &[]);
        rig.mount("bad", ID, json!({}));
        rig.host.remove(ID);
        rig.mount("good", "dev.example.good", json!({}));
        assert_eq!(rig.problems("good"), [], "{tree}");
    }
}
