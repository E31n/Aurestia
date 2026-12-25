//! Each mounted tile owns its queries and at most one guest call. Dropping the tile cancels both.

use std::collections::VecDeque;
use std::sync::Arc;
use std::task::{Context, Poll};

use au_contracts::home::{Action, Size};
use au_contracts::json::Problem;
use au_contracts::rt::BoxFut;
use au_contracts::widget::WidgetFrame;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::data::{Definition, Lists, Targets};
use super::policy::{self, Controls};
use super::script::{Ports, RenderCtx, Script, ScriptError};
use crate::blocks;
use crate::catalog::Resolved;
use crate::frame::{self, Limits};
use crate::manifest::problem;

pub(super) struct Tile {
    pub def: Arc<Definition>,
    pub preview: bool,
    pub controls: Controls,
    pub problems: Vec<Problem>,
    pub size: Size,
    pub config: Value,
    pub suspended: bool,
    frames: watch::Sender<Arc<WidgetFrame>>,
    lists: Lists,
    displayed: Targets,
    runs: VecDeque<u64>,
    due: Option<u64>,
    periodic: Option<u64>,
    earliest: u64,
    script: Option<Box<dyn Script>>,
    running: Option<BoxFut<'static, Call>>,
    redraw: bool,
    presses: VecDeque<String>,
}

struct Call {
    script: Option<Box<dyn Script>>,
    result: Result<Output, ScriptError>,
}

enum Output {
    Render(Value),
    Press(Vec<Action>),
}

pub(super) struct Completion {
    pub actions: Vec<Resolved>,
    pub killed: bool,
}

impl Tile {
    pub fn new(def: Arc<Definition>, preview: bool, frames: watch::Sender<Arc<WidgetFrame>>) -> Self {
        Self {
            def,
            preview,
            frames,
            size: Size::default(),
            config: Value::Null,
            suspended: false,
            problems: Vec::new(),
            controls: Controls::default(),
            lists: Lists::default(),
            displayed: Targets::default(),
            runs: VecDeque::new(),
            due: None,
            periodic: None,
            earliest: 0,
            script: None,
            running: None,
            redraw: false,
            presses: VecDeque::new(),
        }
    }

    pub fn mount(&mut self, size: Size, config: Value, ports: &Arc<Ports>) {
        self.size = size;
        self.config = config;
        self.controls.pictures.clear();
        if !self.suspended {
            self.periodic = self.def.interval.map(|ms| ports.app.mono_ms().saturating_add(ms));
            self.render(ports);
        }
    }

    pub fn stop(&mut self) {
        self.suspended = true;
        self.script = None;
        self.running = None;
        self.presses.clear();
        self.lists = Lists::default();
        self.due = None;
        self.periodic = None;
    }

    pub fn changed(&mut self, topic: &str, now: u64) {
        if self.def.topics.contains(topic) && !self.suspended {
            if topic == "library" {
                self.lists.invalidate();
            }
            self.schedule(now);
        }
    }

    pub fn schedule(&mut self, now: u64) {
        self.due.get_or_insert(now.saturating_add(16).max(self.earliest));
    }

    pub fn deadline(&self) -> Option<u64> {
        if self.suspended || self.redraw {
            return None;
        }
        self.due
            .into_iter()
            .chain(self.periodic)
            .min()
            .map(|due| due.max(self.earliest))
    }

    pub fn run_due(&mut self, now: u64, ports: &Arc<Ports>) {
        if self.deadline().is_some_and(|due| due <= now) {
            self.render(ports);
        }
    }

    fn render(&mut self, ports: &Arc<Ports>) {
        self.due = None;
        if self.running.is_some() {
            // Keep the guest, discard its obsolete tree, and render the most recent size next.
            self.redraw = true;
            return;
        }
        self.redraw = false;
        let now = ports.app.mono_ms();
        // Mounts normally render immediately. A resize storm must still respect the rolling cap.
        self.runs.retain(|at| now.saturating_sub(*at) < 1000);
        if self.runs.len() >= 10
            && let Some(first) = self.runs.front()
        {
            self.earliest = first.saturating_add(1000);
            self.due = Some(self.earliest);
            return;
        }
        self.runs.push_back(now);
        self.earliest = now.saturating_add(100);
        if self.periodic.is_some_and(|due| due <= now) {
            self.periodic = self.def.interval.map(|ms| now.saturating_add(ms));
        }
        if self.def.view.is_none() && ports.runner.is_none() {
            self.periodic = None;
            self.publish(
                json!({"kind":"text","value":"scripts are not available yet"}),
                Vec::new(),
            );
            return;
        }
        let config = self.def.config(self.config.clone());
        let mut values = self.def.values(ports.app.as_ref(), &config, self.size);
        self.lists.refresh(&self.def, &values, self.size, ports.app.as_ref());
        self.lists.add(&mut values, self.def.view.is_none());
        if let Some(view) = &self.def.view {
            let (tree, problems) = view.evaluate(&values, self.size);
            self.publish(tree, problems);
        } else {
            self.start(ports, values.root().clone(), None);
        }
    }

    fn publish(&mut self, mut tree: Value, mut problems: Vec<Problem>) {
        let limits = Limits::default();
        if self.def.view.is_none() {
            let mut remaining = limits.max_blocks;
            policy::picture_refs(&mut tree, 1, &mut remaining);
        }
        let (mut frame, cut) = frame::finish(tree, &limits);
        self.controls
            .check(&mut frame.root, &self.def.info.grants, self.preview);
        problems.extend(cut);
        for name in self.lists.failures() {
            problems.push(problem(format!("data.{name}"), "could not load this list"));
        }
        self.problems = problems;
        self.displayed = self.lists.targets();
        self.frames.send_if_modified(|previous| {
            if previous.revision != 0 && previous.root == frame.root {
                return false;
            }
            frame.revision = previous.revision.saturating_add(1);
            *previous = Arc::new(frame);
            true
        });
    }

    pub fn press(&mut self, id: &str, trying: bool, ports: &Arc<Ports>) -> Vec<Resolved> {
        if self.suspended || self.preview != trying || !self.controls.contains(id) {
            return Vec::new();
        }
        if self.def.view.is_some() {
            let actions = blocks::press_action(id).into_iter().collect();
            return self.actions(actions, ports);
        }
        self.presses.push_back(id.to_owned());
        self.next_press(ports);
        Vec::new()
    }

    fn actions(&mut self, actions: Vec<Action>, ports: &Ports) -> Vec<Resolved> {
        self.problems.retain(|p| p.path != "press");
        policy::resolve(
            actions,
            &self.def.info.grants,
            &self.displayed,
            ports.app.as_ref(),
            &mut self.problems,
        )
    }

    fn next_press(&mut self, ports: &Arc<Ports>) {
        if self.running.is_none()
            && let Some(id) = self.presses.pop_front()
        {
            let config = self.def.config(self.config.clone());
            let mut values = self.def.values(ports.app.as_ref(), &config, self.size);
            self.lists.add(&mut values, true);
            self.start(ports, values.root().clone(), Some(id));
        }
    }

    fn start(&mut self, ports: &Arc<Ports>, values: Value, press: Option<String>) {
        let Some(runner) = ports.runner.clone() else { return };
        let ctx = RenderCtx {
            values,
            ports: ports.clone(),
            id: self.def.info.id.clone(),
            grants: self.def.info.grants.clone(),
        };
        let main = self.def.main.clone();
        let previous = self.script.take();
        self.running = Some(Box::pin(async move {
            let loaded = match (previous, main) {
                (Some(script), _) => Ok(script),
                (_, Some(source)) => runner.load(&source),
                _ => Err(ScriptError::Failed("the script file is missing".into())),
            };
            let mut script = match loaded {
                Ok(script) => script,
                Err(error) => {
                    return Call {
                        script: None,
                        result: Err(error),
                    };
                }
            };
            let result = match press {
                Some(id) => script.press(&id, &ctx).await.map(Output::Press),
                None => script.render(&ctx).await.map(Output::Render),
            };
            Call {
                script: Some(script),
                result,
            }
        }));
    }

    pub fn busy(&self) -> bool {
        self.running.is_some() || self.lists.pending()
    }

    pub fn poll(&mut self, cx: &mut Context<'_>, ports: &Arc<Ports>) -> Poll<Completion> {
        let mut done = Completion {
            actions: Vec::new(),
            killed: false,
        };
        if self.lists.pending() && self.lists.poll(cx).is_ready() {
            self.schedule(ports.app.mono_ms());
            return Poll::Ready(done);
        }
        let Some(job) = &mut self.running else {
            return Poll::Pending;
        };
        let call = std::task::ready!(job.as_mut().poll(cx));
        self.running = None;
        self.script = call.script;
        match call.result {
            Ok(Output::Render(tree)) if !self.redraw => self.publish(tree, Vec::new()),
            Ok(Output::Render(_)) => {}
            Ok(Output::Press(actions)) => done.actions = self.actions(actions, ports),
            Err(error) => {
                self.problems.retain(|p| p.path != "main");
                let message = match error {
                    ScriptError::Killed => {
                        self.script = None;
                        done.killed = true;
                        "the script exceeded its limits".into()
                    }
                    ScriptError::Failed(message) => message,
                };
                self.problems.push(problem("main", message));
            }
        }
        if self.redraw {
            self.render(ports);
        } else {
            self.next_press(ports);
        }
        Poll::Ready(done)
    }
}
