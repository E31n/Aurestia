//! A widget host with the real sandbox.

use std::sync::Arc;

use au_contracts::engine::{EngineApi as _, Query, QueryResult, Slices};
use au_contracts::error::CoreError;
use au_contracts::home::{ArtRef, ArtState, Size};
use au_contracts::json::Problem;
use au_contracts::platform::Dirs;
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Block, Node, Permission, TextValue, WidgetOrigin};
use au_net::http::Net;
use au_testkit::{FakeEngine, FakeFiles};
use au_widgets::catalog::{AppData, Resolved};
use au_widgets::host::{Storage, WidgetHost};
use serde_json::{Value, json};
use tokio::runtime::Runtime;

pub const ID: &str = "dev.example.tile";

struct Source(Arc<FakeEngine>);

impl AppData for Source {
    fn slices(&self) -> &Slices {
        self.0.slices()
    }

    fn query(&self, q: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.0.query(q)
    }

    fn art(&self, _: &ArtRef) -> ArtState {
        ArtState::Loading {
            fallback: "test".into(),
        }
    }

    fn mono_ms(&self) -> u64 {
        self.0.mono_ms()
    }
}

pub struct Rig {
    pub engine: Arc<FakeEngine>,
    pub host: WidgetHost,
    rt: Runtime,
    now: u64,
}

impl Rig {
    pub fn new(net: Option<Arc<Net>>) -> Self {
        let engine = FakeEngine::new();
        let dirs = Dirs {
            data: "/data".into(),
            cache: "/cache".into(),
            logs: "/logs".into(),
        };
        let storage = Storage::new(FakeFiles::new(), dirs);
        let host =
            WidgetHost::new(Arc::new(Source(engine.clone())), net, storage).with_runner(au_widgets::runtime::runner());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        Self {
            engine,
            host,
            rt,
            now: 0,
        }
    }

    pub fn install(&mut self, id: &str, main: &str, uses: &[&str]) {
        let raw = json!({
            "schema":1, "id":id, "name":"Example", "version":"1.0.0", "author":"Test", "license":"MIT",
            "size":{"min":[3,3],"default":[14,10],"max":[40,40]}, "uses":uses, "main":"main.js",
        });
        let grants: Vec<_> = uses.iter().map(|name| Permission::from((*name).to_string())).collect();
        self.host
            .register(&raw, WidgetOrigin::Installed, &grants, Some(main.into()))
            .unwrap();
    }

    /// Everything the scripts have to do now, and what they asked the app for.
    pub fn drain(&mut self) -> Vec<Resolved> {
        let mut effects = Vec::new();
        while let Some(actions) = self.rt.block_on(self.host.step()) {
            effects.extend(actions);
        }
        effects
    }

    pub fn mount(&mut self, instance: &str, id: &str, config: Value) {
        // Far enough apart that the limit of ten runs in a second never counts.
        self.now += 1000;
        self.engine.set_mono_ms(self.now);
        self.host
            .mount(instance, id, Size { w: 14.0, h: 10.0 }, config)
            .unwrap();
        assert!(self.drain().is_empty());
    }

    pub fn root(&mut self, instance: &str) -> Node {
        self.host.frame(instance).borrow().root.clone()
    }

    pub fn text(&mut self, instance: &str) -> String {
        match self.root(instance).block {
            Block::Text {
                value: TextValue::Fixed(text),
                ..
            } => text,
            block => panic!("expected text, got {block:?}, {:?}", self.problems(instance)),
        }
    }

    pub fn problems(&mut self, instance: &str) -> Vec<Problem> {
        self.host
            .widgets()
            .borrow()
            .problems
            .get(instance)
            .cloned()
            .unwrap_or_default()
    }

    /// Runs `main` alone and gives its text.
    pub fn say(&mut self, main: &str, uses: &[&str]) -> String {
        self.install(ID, main, uses);
        self.mount("a", ID, json!({}));
        let text = self.text("a");
        self.host.remove(ID);
        text
    }
}
