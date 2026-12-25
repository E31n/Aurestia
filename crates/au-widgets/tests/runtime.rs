//! What a script widget finds in its sandbox.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod rig;

use std::future::ready;
use std::sync::{Arc, Mutex};

use au_contracts::engine::Intent;
use au_contracts::error::CoreError;
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Block, Color, NumberValue, TextValue};
use au_net::http::{BodyStream, Headers, Net, NetConfig, Transport, TransportRequest};
use au_testkit::FakeRuntime;
use au_widgets::catalog::Resolved;
use futures_util::stream;
use serde_json::json;

use self::rig::{ID, Rig};

#[test]
fn a_script_draws_and_remembers() {
    let mut rig = Rig::new(None);
    let main = r#"
      let count = 0;
      export default {
        render(ctx) { return text(`${++count}: ${ctx.config.name} is ${ctx.size.w} wide`, { role: "title" }); },
      };"#;
    rig.install(ID, main, &[]);
    rig.mount("a", ID, json!({"name":"This one"}));
    assert_eq!(rig.text("a"), "1: This one is 14 wide");
    rig.mount("a", ID, json!({"name":"Still it"}));
    assert_eq!(rig.text("a"), "2: Still it is 14 wide");
    // Another tile has a script of its own.
    rig.mount("b", ID, json!({"name":"The other"}));
    assert_eq!(rig.text("b"), "1: The other is 14 wide");
}

#[test]
fn it_sees_only_what_it_was_granted() {
    let mut rig = Rig::new(None);
    let main = r#"export default { render: ctx => text([typeof ctx.playing, typeof ctx.queue, typeof ctx.system.time, typeof ctx.theme].join(" ")) }"#;
    assert_eq!(rig.say(main, &["playing"]), "object undefined number object");
    assert_eq!(rig.say(main, &[]), "undefined undefined number object");
}

#[test]
fn what_it_gets_cannot_be_changed() {
    let mut rig = Rig::new(None);
    let main = r#"export default { render(ctx) {
      const tries = [() => ctx.size.w = 1, () => ctx.more = 1, () => ctx.do = 1, () => ctx.net.get = 1, () => delete ctx.config];
      return text(tries.filter(change => { try { change(); return true } catch { return false } }).length + " " + ctx.size.w);
    } }"#;
    assert_eq!(rig.say(main, &[]), "0 14");
}

#[test]
fn helpers_build_blocks() {
    let mut rig = Rig::new(None);
    let main = r##"export default { render: () => column({ gap: 1, pad: 2 }, [
      row([text(7), false, null, undefined, [text("in a list")]]),
      stack([cover(3, { size: 5 })]),
      grid({ columns: 3 }, [picture("cat.png")]),
      scroll([icon("heart", { color: "#ff0000" })]),
      carousel({ every: 9 }, [emblem({ size: 4 })]),
      bar(live.progress), ring(0.5, { width: 1 }, [text(live.left)]),
      chart([1, 2, 3], { style: "line" }), stars(4), spectrum({ style: "burst" }), lyric({ lines: 3 }),
      button({ text: "Go", press: "go" }), slider("volume"), toggle("ambient:rain"), space({ grow: 1 }),
    ]) }"##;
    rig.install(
        ID,
        main,
        &["playing", "lyrics", "do:playback", "do:sound", "do:library"],
    );
    rig.mount("a", ID, json!({}));
    assert_eq!(rig.problems("a"), []);
    let root = rig.root("a");
    assert!((root.common.pad - 2.0).abs() < 0.01);
    let Block::Column { children, .. } = root.block else {
        panic!("a column")
    };
    let kinds: Vec<_> = children
        .iter()
        .map(|child| {
            serde_json::to_value(child).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        kinds.join(" "),
        "row stack grid scroll carousel bar ring chart stars spectrum lyric button slider toggle space"
    );
    let Block::Row { children: row, .. } = &children[0].block else {
        panic!("a row")
    };
    assert_eq!(row.len(), 2, "what is false is left out, and lists are opened");
    assert!(matches!(&row[0].block, Block::Text { value: TextValue::Fixed(text), .. } if text == "7"));
    let Block::Scroll { children: icons } = &children[3].block else {
        panic!("a scroll")
    };
    assert!(matches!(&icons[0].block, Block::Icon { name, color: Color::Fixed(_), .. } if name == "heart"));
    assert!(matches!(&children[4].block, Block::Carousel { every_s, .. } if (*every_s - 9.0).abs() < 0.01));
    assert!(matches!(
        &children[5].block,
        Block::Bar {
            value: NumberValue::Live(_),
            ..
        }
    ));
    assert!(matches!(&children[6].block, Block::Ring { children, .. } if children.len() == 1));
    assert_eq!(children[11].common.press.as_deref(), Some("go"));
}

#[test]
fn a_press_acts_and_a_picture_does_not() {
    let mut rig = Rig::new(None);
    let main = r#"export default {
      render(ctx) {
        let refused = "";
        try { ctx.do("playback.next") } catch (error) { refused = error.message }
        return text(refused, { press: "next", hold: "many" });
      },
      async onPress(id, ctx) {
        await null;
        if (id === "next") ctx.do("playback.next");
        else for (let i = 0; i < 9; i++) ctx.do("playback.volume", { to: 0.5 });
      },
    }"#;
    rig.install(ID, main, &["do:playback"]);
    rig.mount("a", ID, json!({}));
    assert_eq!(rig.text("a"), "ctx.do works only while onPress is running");
    assert!(rig.host.press("a", "next").is_empty());
    assert!(
        matches!(rig.drain().as_slice(), [Resolved::Intent(Intent::Playback(_))]),
        "one step forward"
    );
    assert!(rig.host.press("a", "many").is_empty());
    assert_eq!(rig.drain().len(), 4);
    assert_eq!(rig.problems("a").len(), 1, "it names what was too much");
}

#[test]
fn same_input_same_tree() {
    let mut rig = Rig::new(None);
    let main = r#"export default { render: ctx => text([
      Date.now() === ctx.now, new Date().getTime() === ctx.now, new Date(5).getTime(), new Date(5) instanceof Date,
      new Date(5).constructor === Date, Date.UTC(1970, 0, 2), typeof Date(), typeof performance, typeof WeakRef,
      Math.random(), Math.random(),
    ].join(" ")) }"#;
    rig.install(ID, main, &[]);
    rig.mount("a", ID, json!({}));
    let first = rig.text("a");
    assert!(
        first.starts_with("true true 5 true true 86400000 string undefined undefined 0."),
        "{first}"
    );
    let numbers: Vec<_> = first.rsplitn(3, ' ').take(2).collect();
    assert_ne!(numbers[0], numbers[1]);
    for _ in 0..200 {
        rig.mount("a", ID, json!({}));
        assert_eq!(rig.text("a"), first);
    }
    assert_eq!(rig.host.frame("a").borrow().revision, 1, "the screen had nothing to do");
}

#[test]
fn errors_show_line_and_column() {
    let mut rig = Rig::new(None);
    for (main, message) in [
        (
            "export default {\n  render(ctx) { return ctx.queue.next; }\n}",
            "main.js:2:",
        ),
        ("export default {\n  render( {\n}", "main.js:"),
        ("export default 7", "must export default"),
        ("export default { render() { throw 'plain' } }", "plain"),
    ] {
        rig.install(ID, main, &[]);
        rig.mount("a", ID, json!({}));
        let problems = rig.problems("a");
        assert!(
            problems.len() == 1 && problems[0].path == "main" && problems[0].message.contains(message),
            "{problems:?}"
        );
        rig.host.remove(ID);
    }
    // It goes on when the reason is gone, with the same script.
    let main =
        "let n = 0; export default { render(ctx) { n++; if (ctx.config.bad) throw new Error('no'); return text(n) } }";
    rig.install(ID, main, &[]);
    rig.mount("a", ID, json!({}));
    rig.mount("a", ID, json!({"bad":true}));
    assert_eq!(rig.text("a"), "1", "the last good picture stays");
    rig.mount("a", ID, json!({}));
    assert_eq!((rig.text("a").as_str(), rig.problems("a").len()), ("3", 0));
}

#[test]
fn storage_and_net_go_through_the_host() {
    struct Hello(Mutex<Vec<String>>);
    impl Transport for Hello {
        fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
            self.0.lock().unwrap().push(request.url.to_string());
            let hello = stream::once(async { Ok(br#"{"hello":"world"}"#.to_vec()) });
            Box::pin(ready(Ok(BodyStream::from_stream(
                200,
                request.url,
                Headers::new(),
                hello,
            ))))
        }
    }
    let seen = Arc::new(Hello(Mutex::default()));
    let config = NetConfig {
        transport: Some(seen.clone()),
        ..NetConfig::default()
    };
    let mut rig = Rig::new(Some(Net::new(config, FakeRuntime::new())));
    let main = r#"export default { async render(ctx) {
      const said = [];
      const attempt = async what => { try { said.push(await what()) } catch (error) { said.push(error.code) } };
      await attempt(async () => (await ctx.net.get("https://api.example.com/hello")).json().hello);
      await attempt(() => ctx.net.get("https://api.example.com/again"));
      await attempt(() => ctx.net.get("https://elsewhere.example.com/"));
      await attempt(async () => { await ctx.storage.set("a", { n: 1 }); return (await ctx.storage.get("a")).n });
      await attempt(() => ctx.storage.get("nothing"));
      return text(said.map(String).join(" "));
    } }"#;
    assert_eq!(
        rig.say(main, &["net:api.example.com", "storage"]),
        "world rateLimited notAllowed 1 null"
    );
    assert_eq!(*seen.0.lock().unwrap(), ["https://api.example.com/hello"]);
    assert_eq!(
        rig.say(main, &[]),
        "notAllowed notAllowed notAllowed notAllowed notAllowed"
    );
}
