//! A serialized edit must still identify what the user was looking at when they made it.
#![cfg(test)]

use au_contracts::engine::{PlaybackIntent, Query, QueryResult, QueueIntent, QueueSlice};
use au_contracts::platform::crossing;
use au_contracts::provider::PlaylistWrite;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

fn round_trip<T: DeserializeOwned + Serialize>(value: &Value) -> Value {
    let typed: T = serde_json::from_value(value.clone()).unwrap();
    let bytes = crossing(|| rmp_serde::to_vec_named(&typed)).unwrap();
    let copy: T = rmp_serde::from_slice(&bytes).unwrap();
    crossing(|| serde_json::to_value(copy)).unwrap()
}

#[test]
fn a_drag_never_loses_its_queue() {
    for mut value in [
        json!({"kind":"remove","ordinals":[5, 7]}),
        json!({"kind":"move","ordinal":5,"before":7}),
        json!({"kind":"jumpTo","ordinal":7}),
        json!({"kind":"clear"}),
    ] {
        for id in [11, 13] {
            value["queue"] = json!(id);
            assert_eq!(round_trip::<QueueIntent>(&value), value);
        }
        value.as_object_mut().unwrap().remove("queue");
        assert!(serde_json::from_value::<QueueIntent>(value).is_err());
    }
}

#[test]
fn rename_and_delete_carry_the_revision_seen_by_the_editor() {
    for mut edit in [
        json!({"kind":"rename","name":"New","key":"daily"}),
        json!({"kind":"delete","key":"daily"}),
    ] {
        for base in [json!("one"), json!("two"), Value::Null] {
            edit["base"] = base;
            assert_eq!(round_trip::<PlaylistWrite>(&edit), edit);
        }
    }
}

#[test]
fn a_long_queue_exposes_time_beyond_the_first_fifty() {
    let mut value = serde_json::to_value(QueueSlice::default()).unwrap();
    value["count"] = json!(120_000);
    value["afterCurrentMs"] = json!(20_000_000_000_u64);
    assert_eq!(round_trip::<QueueSlice>(&value), value);
}

#[test]
fn a_connection_test_uses_the_query_reply_and_protects_the_password() {
    let request = json!({"kind":"testSource","config":{"id":1,"kind":"local","name":"a","priority":0,
        "enabled":true,"username":null,"baseUrl":null,"options":{}},"secret":"demo-only"});
    let query: Query = serde_json::from_value(request.clone()).unwrap();
    assert!(serde_json::to_value(&query).is_err());
    assert!(!format!("{query:?}").contains("demo-only"));
    assert_eq!(round_trip::<Query>(&request), request);
    let response = json!({"kind":"sourceHealth","value":{"capabilities":1,"latencyMs":100,"serverName":"A",
        "serverVersion":null,"warning":null}});
    assert_eq!(round_trip::<QueryResult>(&response), response);
}

#[test]
fn two_seeks_in_one_clock_tick_are_distinguishable() {
    for sequence in [81, 82] {
        let attempt = json!({"kind":"seekTo","ms":120,"play":5,"sequence":sequence});
        assert_eq!(round_trip::<PlaybackIntent>(&attempt), attempt);
    }
}
