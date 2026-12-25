//! The network and battery watchers map the system, smooth flapping and stay quiet on small battery changes.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::CoreError;
use au_contracts::platform::{Battery, Network};
use au_contracts::rt::BoxFut;
use au_platform::battery;
use au_platform::network::{self, Notifier, Status, Subscription, System as NetworkSystem};
use au_testkit::FakeRuntime;

struct FakeNetwork {
    state: Mutex<Status>,
    notifier: Mutex<Option<Notifier>>,
    unregistered: Arc<AtomicBool>,
}

impl FakeNetwork {
    fn new(state: Status) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(state),
            notifier: Mutex::new(None),
            unregistered: Arc::new(AtomicBool::new(false)),
        })
    }

    fn set(&self, state: Status) {
        *lock(&self.state) = state;
        if let Some(notifier) = lock(&self.notifier).clone() {
            notifier.notify();
        }
    }

    fn unregistered(&self) -> bool {
        self.unregistered.load(Ordering::SeqCst)
    }
}

impl NetworkSystem for FakeNetwork {
    fn state(&self) -> BoxFut<'_, Status> {
        let state = *lock(&self.state);
        Box::pin(std::future::ready(state))
    }

    fn subscribe(&self, notify: Notifier) -> BoxFut<'_, Result<Subscription, CoreError>> {
        self.unregistered.store(false, Ordering::SeqCst);
        *lock(&self.notifier) = Some(notify);
        let flag = Arc::clone(&self.unregistered);
        Box::pin(std::future::ready(Ok::<Subscription, CoreError>(Subscription::new(
            move || {
                flag.store(true, Ordering::SeqCst);
            },
        ))))
    }
}

struct FakeBattery {
    value: Mutex<Option<Battery>>,
}

impl FakeBattery {
    fn new(value: Option<Battery>) -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(value),
        })
    }

    fn set(&self, value: Option<Battery>) {
        *lock(&self.value) = value;
    }
}

impl battery::System for FakeBattery {
    fn read(&self) -> Result<Option<Battery>, CoreError> {
        Ok(*lock(&self.value))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn charge(percent: u8, charging: bool) -> Option<Battery> {
    Some(Battery { percent, charging })
}

#[test]
fn maps_system_states() {
    let cases = [
        (Status::Unmetered, Network::Unmetered),
        (Status::Metered, Network::Metered),
        (Status::Offline, Network::Offline),
    ];
    for (raw, expected) in cases {
        let rt = FakeRuntime::new();
        let system = FakeNetwork::new(raw);
        let watch = network::watch_with(rt.clone(), system);
        rt.run_until_idle();
        assert_eq!(*watch.receiver.borrow(), expected);
    }
}

#[test]
fn unknown_is_unmetered() {
    let rt = FakeRuntime::new();
    let system = FakeNetwork::new(Status::Unknown);
    let watch = network::watch_with(rt.clone(), system);
    rt.run_until_idle();
    assert_eq!(*watch.receiver.borrow(), Network::Unmetered);
}

#[test]
fn flapping_is_smoothed() {
    let rt = FakeRuntime::new();
    let system = FakeNetwork::new(Status::Unmetered);
    let watch = network::watch_with(rt.clone(), system.clone());
    rt.run_until_idle();
    assert_eq!(*watch.receiver.borrow(), Network::Unmetered);

    system.set(Status::Metered);
    rt.advance_ms(1_000);
    system.set(Status::Unmetered);
    rt.advance_ms(2_000);
    assert_eq!(
        *watch.receiver.borrow(),
        Network::Unmetered,
        "a change shorter than 3 s is ignored"
    );

    system.set(Status::Offline);
    rt.advance_ms(2_999);
    assert_eq!(*watch.receiver.borrow(), Network::Unmetered);
    rt.advance_ms(1);
    assert_eq!(*watch.receiver.borrow(), Network::Offline);
}

#[test]
fn callbacks_are_unregistered_when_the_receiver_or_watcher_goes() {
    let rt = FakeRuntime::new();
    let system = FakeNetwork::new(Status::Unmetered);
    let watch = network::watch_with(rt.clone(), system.clone());
    rt.run_until_idle();
    assert!(!system.unregistered());

    drop(watch.receiver);
    rt.run_until_idle();
    assert!(system.unregistered(), "dropping the last receiver unregisters");

    let system = FakeNetwork::new(Status::Unmetered);
    let watch = network::watch_with(rt.clone(), system.clone());
    rt.run_until_idle();
    assert!(!system.unregistered());
    drop(watch);
    assert!(system.unregistered(), "dropping the watcher unregisters");
}

#[test]
fn no_battery_is_none() {
    let rt = FakeRuntime::new();
    let system = FakeBattery::new(None);
    let watch = battery::watch_with(rt.clone(), system.clone());
    rt.run_until_idle();
    assert_eq!(*watch.receiver.borrow(), None);

    let present = Battery {
        percent: 50,
        charging: false,
    };
    system.set(Some(present));
    rt.advance_ms(10_000);
    assert_eq!(*watch.receiver.borrow(), None);
    rt.advance_ms(5_000);
    assert_eq!(*watch.receiver.borrow(), Some(present));

    system.set(None);
    rt.advance_ms(15_000);
    assert_eq!(*watch.receiver.borrow(), None);
}

#[test]
fn battery_changes_are_rate_limited() {
    let rt = FakeRuntime::new();
    let system = FakeBattery::new(charge(50, false));
    let watch = battery::watch_with(rt.clone(), system.clone());
    rt.run_until_idle();
    assert_eq!(*watch.receiver.borrow(), charge(50, false));

    system.set(charge(51, false));
    rt.advance_ms(15_000);
    assert_eq!(
        *watch.receiver.borrow(),
        charge(50, false),
        "a 1 % change waits for a minute"
    );
    rt.advance_ms(44_999);
    assert_eq!(*watch.receiver.borrow(), charge(50, false));
    rt.advance_ms(1);
    assert_eq!(*watch.receiver.borrow(), charge(51, false));

    system.set(charge(52, false));
    rt.advance_ms(59_999);
    assert_eq!(*watch.receiver.borrow(), charge(51, false));
    system.set(charge(52, true));
    rt.advance_ms(15_000);
    assert_eq!(
        *watch.receiver.borrow(),
        charge(52, true),
        "a charging change is sent at once"
    );
}
