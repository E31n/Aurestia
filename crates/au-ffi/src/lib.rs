//! The core for Kotlin. UniFFI owns the handles, serde owns the contract.
mod audio;
pub mod dsp;
pub mod home;
pub mod live;
mod platform;
mod subscription;

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use au_contracts::engine::EngineApi;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Platform;
use au_contracts::rt::Runtime;
use au_engine::Engine;
use au_engine::compose::android::android;
use au_platform::runtime::TokioRuntime;
use tokio::sync::oneshot;

pub use audio::{Ears, Speaker};
use platform::Phone;
pub use platform::{Device, MusicSink};
pub use subscription::Subscription;

uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod verifier {
    use jni::errors::ThrowRuntimeExAndDefault;
    use jni::objects::{JClass, JObject};
    use jni::{EnvUnowned, jni_mangle};

    #[jni_mangle("dev.aurestia.bridge.Verifier")]
    pub fn initialize<'caller>(mut env: EnvUnowned<'caller>, _: JClass<'caller>, context: JObject<'caller>) {
        env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
            .resolve::<ThrowRuntimeExAndDefault>();
    }
}

#[derive(Debug, uniffi::Error)]
pub enum BridgeError {
    Core { json: String },
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("core operation failed")
    }
}

impl std::error::Error for BridgeError {}

impl From<CoreError> for BridgeError {
    fn from(error: CoreError) -> Self {
        Self::Core {
            json: serde_json::to_string(&error).unwrap_or_default(),
        }
    }
}

impl From<serde_json::Error> for BridgeError {
    fn from(_: serde_json::Error) -> Self {
        invalid()
    }
}

fn invalid() -> BridgeError {
    CoreError::new(ErrorCode::InvalidInput, "invalid contract data").into()
}

fn cancelled() -> BridgeError {
    CoreError::new(ErrorCode::Cancelled, "task stopped").into()
}

/// Read-only preview. No script is evaluated until the owner enables it.
#[derive(uniffi::Record)]
pub struct ScriptPluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub entry: String,
    pub hosts: Vec<String>,
}

#[uniffi::export]
pub fn inspect_script_plugin(document: String) -> Result<ScriptPluginInfo, BridgeError> {
    let manifest = au_platform::plugins::parse_manifest(&document).map_err(|_| invalid())?;
    Ok(ScriptPluginInfo {
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        entry: manifest.main.ok_or_else(invalid)?,
        hosts: manifest.hosts,
    })
}

// UniFFI polls from Kotlin threads. Engine tasks need Tokio timers and IO.
// Dropping a UniFFI future drops this handle, aborting the task and its query.
async fn run<T: Send + 'static>(
    rt: &dyn Runtime,
    future: impl Future<Output = T> + Send + 'static,
) -> Result<T, BridgeError> {
    let (send, receive) = oneshot::channel();
    let _job = rt.spawn(
        "Android",
        Box::pin(async move {
            let _ = send.send(future.await);
        }),
    );
    receive.await.map_err(|_| cancelled())
}

fn reserve(data: &Path) -> Result<File, CoreError> {
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data.join("core.lock"))
        .map_err(|_| CoreError::new(ErrorCode::PermissionDenied, "cannot open app data"))?;
    lock.try_lock()
        .map_err(|_| CoreError::new(ErrorCode::Conflict, "library already open"))?;
    Ok(lock)
}

#[derive(uniffi::Object)]
pub struct NativeCore {
    engine: Engine,
    phone: Arc<Phone>,
    rt: Arc<dyn Runtime>,
    _lock: File,
}

#[uniffi::export]
pub async fn open_core(
    device: Box<dyn Device>,
    speaker: Box<dyn Speaker>,
    network: String,
    battery: String,
) -> Result<Arc<NativeCore>, BridgeError> {
    let phone = Phone::new(device, &network, &battery)?;
    let lock = reserve(Path::new(&phone.dirs().data))?;
    let rt = TokioRuntime::new()?;
    let audio = Arc::new(audio::Player(speaker, rt.clone()));
    let engine = run(rt.as_ref(), android(phone.clone(), audio, rt.clone())).await??;
    Ok(Arc::new(NativeCore {
        engine,
        phone,
        rt,
        _lock: lock,
    }))
}

#[uniffi::export]
impl NativeCore {
    pub fn dispatch(&self, json: String) -> Result<(), BridgeError> {
        self.engine.dispatch(serde_json::from_str(&json)?);
        Ok(())
    }
    pub fn mono_ms(&self) -> i64 {
        self.engine.mono_ms() as i64
    }
    pub fn next_seek_sequence(&self) -> i64 {
        self.engine.next_seek_sequence() as i64
    }
    pub async fn query(&self, json: String) -> Result<String, BridgeError> {
        let query = self.engine.query(serde_json::from_str(&json)?);
        let result = run(self.rt.as_ref(), query).await??;
        Ok(serde_json::to_string(&result)?)
    }
    pub fn subscribe(&self, topic: String, instance: Option<String>) -> Result<Arc<Subscription>, BridgeError> {
        subscription::subscribe(&self.engine, &topic, instance.as_deref())
    }
    pub async fn next_notice(&self) -> Result<String, BridgeError> {
        Ok(serde_json::to_string(&self.engine.next_notice().await)?)
    }
    pub async fn next_request(&self) -> Result<String, BridgeError> {
        Ok(serde_json::to_string(&self.engine.next_request().await)?)
    }
    pub fn device_state(&self, network: String, battery: String) -> Result<(), BridgeError> {
        self.phone.network.send_replace(serde_json::from_str(&network)?);
        self.phone.battery.send_replace(serde_json::from_str(&battery)?);
        Ok(())
    }
    pub async fn shutdown(&self) -> Result<(), BridgeError> {
        let engine = self.engine.shutdown();
        run(self.rt.as_ref(), engine).await
    }
}

#[cfg(test)]
mod tests;
