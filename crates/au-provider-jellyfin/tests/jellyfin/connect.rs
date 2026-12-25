//! Logging in and checking a Jellyfin source.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Secret;
use au_contracts::provider::{Capabilities, MediaProvider};
use au_net::http::Method;
use au_provider_jellyfin::JellyfinProvider;
use serde_json::json;

use crate::support::{
    Answer, BASE, PASSWORD, Seen, TOKEN, config, fake_net, login_result, password_header, public_info, token_header,
    user,
};

fn working_handler(seen: &Seen) -> Answer {
    match seen.path() {
        "/System/Info/Public" => Answer::json(public_info("Home Jellyfin", "10.11.11")),
        "/Users/AuthenticateByName" => Answer::json(login_result(TOKEN, "user-1")),
        "/Users/Me" => Answer::json(user("user-1")),
        _ => Answer::status(404, Vec::new()),
    }
}

fn provider_with_password(
    net: std::sync::Arc<au_net::http::Net>,
    rt: std::sync::Arc<au_testkit::FakeRuntime>,
) -> JellyfinProvider {
    JellyfinProvider::new(config(), Some(Secret::new(PASSWORD)), net, rt).expect("provider builds")
}

#[test]
fn login_then_token() {
    let (rt, fake, net) = fake_net(working_handler);
    let provider = provider_with_password(net, rt.clone());
    let first = rt.block_on(provider.health()).expect("first health");
    let second = rt.block_on(provider.health()).expect("second health");
    assert_eq!(first.server_name, "Home Jellyfin");
    assert_eq!(first.server_version.as_deref(), Some("10.11.11"));
    assert_eq!(second.server_name, "Home Jellyfin");
    assert_eq!(first.latency_ms, 0);
    assert_eq!(
        first.capabilities,
        Capabilities::INDEXABLE
            | Capabilities::LIVE_SEARCH
            | Capabilities::LIKES
            | Capabilities::PLAYLISTS_READ
            | Capabilities::PLAYLISTS_WRITE
            | Capabilities::LYRICS
            | Capabilities::WORD_LYRICS
            | Capabilities::SIMILAR
            | Capabilities::REPORT
            | Capabilities::TRANSCODE
    );

    let seen = fake.seen();
    let logins: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/Users/AuthenticateByName")
        .collect();
    assert_eq!(logins.len(), 1, "the name and password are used once");
    let login = logins[0];
    assert_eq!(login.method, Method::Post);
    let expected_password_header = password_header();
    assert_eq!(
        login.header("authorization"),
        Some(expected_password_header.as_str()),
        "the login request introduces the configured device without a token"
    );
    let body = login.json_body();
    assert_eq!(body["Username"].as_str(), Some("listener"));
    assert_eq!(body["Pw"].as_str(), Some(PASSWORD));

    for request in &seen {
        assert!(request.url.as_str().starts_with(BASE), "only the invented host");
        assert!(!request.url.as_str().contains(PASSWORD));
        assert!(!request.url.as_str().contains(TOKEN));
        if request.path() != "/Users/AuthenticateByName" {
            assert!(
                !request
                    .body
                    .windows(PASSWORD.len())
                    .any(|window| window == PASSWORD.as_bytes()),
                "the password is sent only with the login"
            );
            assert!(
                !format!("{:?}", request.headers).contains(TOKEN),
                "headers hide their values"
            );
        }
    }

    let expected_token_header = token_header(TOKEN);
    let me: Vec<&Seen> = seen.iter().filter(|request| request.path() == "/Users/Me").collect();
    assert_eq!(me.len(), 2);
    for request in me {
        assert_eq!(request.header("authorization"), Some(expected_token_header.as_str()));
    }
}

#[test]
fn login_helper_returns_token() {
    let (rt, fake, net) = fake_net(working_handler);
    let login = rt
        .block_on(JellyfinProvider::login(&config(), &Secret::new(PASSWORD), net.as_ref()))
        .expect("login");
    assert_eq!(login.token.expose(), TOKEN);
    assert_eq!(login.user_id, "user-1");

    let provider =
        JellyfinProvider::with_token(config(), login.token.clone(), net.clone(), rt.clone()).expect("provider builds");
    let health = rt.block_on(provider.health()).expect("health");
    assert_eq!(health.server_name, "Home Jellyfin");

    let seen = fake.seen();
    assert_eq!(
        seen.iter()
            .filter(|request| request.path() == "/Users/AuthenticateByName")
            .count(),
        1
    );
    let expected_token_header = token_header(TOKEN);
    let me: Vec<&Seen> = seen.iter().filter(|request| request.path() == "/Users/Me").collect();
    assert_eq!(me.len(), 1);
    assert_eq!(me[0].header("authorization"), Some(expected_token_header.as_str()));
}

#[test]
fn health_names_the_problem() {
    let (rt, _fake, net) = fake_net(|seen| match seen.path() {
        "/System/Info/Public" => Answer::json(public_info("Home Jellyfin", "10.11.11")),
        "/Users/AuthenticateByName" => Answer::status(401, Vec::new()),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = provider_with_password(net, rt.clone());
    let error = rt.block_on(provider.health()).expect_err("wrong password");
    assert_eq!(error.code, ErrorCode::Unauthorized);
    assert!(!format!("{error:?}").contains(PASSWORD));

    let (rt, _fake, net) = fake_net(|_| Answer::status(200, b"<html>not jellyfin</html>".to_vec()));
    let provider = provider_with_password(net, rt.clone());
    let error = rt.block_on(provider.health()).expect_err("not Jellyfin");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    let (rt, _fake, net) = fake_net(|_| Answer::json(json!({ "ServerName": "Something else" })));
    let provider = provider_with_password(net, rt.clone());
    let error = rt.block_on(provider.health()).expect_err("not Jellyfin");
    assert_eq!(error.code, ErrorCode::InvalidInput);

    let (rt, _fake, net) = fake_net(|seen| match seen.path() {
        "/System/Info/Public" => Answer::json(public_info("Old Jellyfin", "10.10.7")),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = provider_with_password(net, rt.clone());
    let error = rt.block_on(provider.health()).expect_err("too old");
    assert_eq!(error.code, ErrorCode::Unsupported);

    let (rt, _fake, net) = fake_net(|_| {
        Answer::Error(CoreError::new(
            ErrorCode::Certificate {
                sha256: "abc123".into(),
            },
            "the certificate is not trusted",
        ))
    });
    let provider = provider_with_password(net, rt.clone());
    let error = rt.block_on(provider.health()).expect_err("certificate problem");
    assert_eq!(
        error.code,
        ErrorCode::Certificate {
            sha256: "abc123".into()
        }
    );

    let (rt, _fake, net) = fake_net(working_handler);
    let provider = provider_with_password(net, rt.clone());
    let health = rt.block_on(provider.health()).expect("healthy");
    assert_eq!(health.server_name, "Home Jellyfin");
    assert_eq!(health.server_version.as_deref(), Some("10.11.11"));
    assert_eq!(
        health.capabilities,
        Capabilities::INDEXABLE
            | Capabilities::LIVE_SEARCH
            | Capabilities::LIKES
            | Capabilities::PLAYLISTS_READ
            | Capabilities::PLAYLISTS_WRITE
            | Capabilities::LYRICS
            | Capabilities::WORD_LYRICS
            | Capabilities::SIMILAR
            | Capabilities::REPORT
            | Capabilities::TRANSCODE
    );
    assert_eq!(health.warning, None);
    assert_eq!(health.latency_ms, 0);
}
