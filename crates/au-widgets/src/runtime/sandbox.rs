use std::sync::mpsc as blocking;
use std::thread;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use au_contracts::rt::BoxFut;
use au_net::http::Headers;
use au_script::{Host, Limits, Stop};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::host::{RenderCtx, Script, ScriptError, ScriptRunner};

const PRELUDE: &str = include_str!("prelude.js");
/// A full frame is a third of this.
const LONGEST: usize = 2 << 20;

pub(super) struct Sandbox;

impl ScriptRunner for Sandbox {
    fn load(&self, main: &str) -> Result<Box<dyn Script>, ScriptError> {
        let (jobs, work) = blocking::channel::<String>();
        let (tell, heard) = mpsc::unbounded_channel();
        let main = main.to_owned();
        thread::Builder::new()
            .name("widget".into())
            // The engine needs some of it for itself, on top of the limit for scripts.
            .stack_size(4 << 20)
            .spawn(move || live(&main, &work, &tell))
            .map_err(|error| ScriptError::Failed(error.to_string()))?;
        Ok(Box::new(Guest { jobs, heard }))
    }
}

/// The whole life of one script. It ends with the first limit it breaks, or when nobody holds its [Guest] any more.
fn live(main: &str, work: &blocking::Receiver<String>, tell: &mpsc::UnboundedSender<Heard>) {
    let mut script: Option<au_script::Script> = None;
    while let Ok(call) = work.recv() {
        // It is loaded with the first call, which can answer what it asks meanwhile.
        let answer = match &mut script {
            Some(script) => script.call(&call),
            None => au_script::Script::start(Limits::WIDGET, PRELUDE, main, Door(tell.clone()))
                .and_then(|new| script.insert(new).call(&call)),
        };
        let killed = matches!(answer, Err(Stop::Killed(_)));
        if tell.send(Heard::Answer(answer)).is_err() || killed {
            break;
        }
    }
}

enum Heard {
    Question(String, blocking::Sender<String>),
    Answer(Result<String, Stop>),
}

struct Door(mpsc::UnboundedSender<Heard>);

impl Host for Door {
    fn ask(&mut self, question: &str) -> String {
        let (reply, answer) = blocking::channel();
        let _ = self.0.send(Heard::Question(question.to_owned(), reply));
        // Nobody is there any more. The script fails over it, and its thread ends.
        answer.recv().unwrap_or_default()
    }
}

/// A call that is given up takes the script with it: its answer would be taken for that of the next call.
struct Guest {
    jobs: blocking::Sender<String>,
    heard: mpsc::UnboundedReceiver<Heard>,
}

impl Guest {
    async fn call(&mut self, press: Option<&str>, ctx: &RenderCtx) -> Result<Value, ScriptError> {
        let gone = || ScriptError::Killed("the script has gone".into());
        let call = json!({ "press": press, "values": ctx.values() }).to_string();
        self.jobs.send(call).map_err(|_| gone())?;
        loop {
            match self.heard.recv().await.ok_or_else(gone)? {
                Heard::Question(question, reply) => {
                    let _ = reply.send(answer(&question, ctx).await);
                }
                Heard::Answer(Ok(text)) if text.len() > LONGEST => {
                    return Err(ScriptError::Failed("the script returned too much".into()));
                }
                Heard::Answer(Ok(text)) => {
                    return serde_json::from_str(&text)
                        .map_err(|_| ScriptError::Failed("the blocks are nested too deeply".into()));
                }
                Heard::Answer(Err(stop)) => {
                    return Err(match stop {
                        Stop::Killed(_) => ScriptError::Killed(stop.to_string()),
                        Stop::Failed(_) => ScriptError::Failed(stop.brief()),
                    });
                }
            }
        }
    }
}

impl Script for Guest {
    fn render<'a>(&'a mut self, ctx: &'a RenderCtx) -> BoxFut<'a, Result<Value, ScriptError>> {
        Box::pin(self.call(None, ctx))
    }

    fn press<'a>(&'a mut self, id: &'a str, ctx: &'a RenderCtx) -> BoxFut<'a, Result<Vec<Action>, ScriptError>> {
        Box::pin(async move {
            let asked = self.call(Some(id), ctx).await?;
            let asked: Vec<Asked> =
                serde_json::from_value(asked).map_err(|_| ScriptError::Failed("ctx.do needs a name".into()))?;
            Ok(asked
                .into_iter()
                .map(|one| {
                    let mut action = Action::new(&one.name);
                    if one.args.is_object() {
                        action.args = one.args;
                    }
                    action
                })
                .collect())
        })
    }
}

#[derive(Deserialize)]
struct Asked {
    name: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "camelCase")]
enum Question {
    Now,
    Get {
        url: String,
        #[serde(default)]
        headers: serde_json::Map<String, Value>,
    },
    Read {
        key: String,
    },
    Store {
        key: String,
        value: Value,
    },
}

async fn answer(question: &str, ctx: &RenderCtx) -> String {
    let answer = match serde_json::from_str(question) {
        Ok(question) => respond(question, ctx).await,
        Err(_) => Err(CoreError::new(ErrorCode::InvalidInput, "a widget cannot ask for that")),
    };
    match answer {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": { "code": code(&error.code), "message": error.message } }),
    }
    .to_string()
}

async fn respond(question: Question, ctx: &RenderCtx) -> Result<Value, CoreError> {
    match question {
        Question::Now => Ok(ctx.values()["now"].clone()),
        Question::Get { url, headers: given } => {
            let mut headers = Headers::new();
            for (name, value) in &given {
                if let Some(value) = value.as_str() {
                    headers.insert(name, value);
                }
            }
            let body = ctx.get(&url, headers).await?;
            Ok(String::from_utf8_lossy(&body).into())
        }
        Question::Read { key } => Ok(ctx.read(&key).await?.unwrap_or(Value::Null)),
        Question::Store { key, value } => ctx.store(&key, value).await.map(|()| Value::Null),
    }
}

fn code(code: &ErrorCode) -> &'static str {
    match code {
        ErrorCode::PermissionDenied => "notAllowed",
        ErrorCode::RateLimited { .. } => "rateLimited",
        ErrorCode::StorageFull => "full",
        ErrorCode::Offline => "offline",
        ErrorCode::InvalidInput => "invalid",
        _ => "unavailable",
    }
}
