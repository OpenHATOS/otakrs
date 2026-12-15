use futures_util::{SinkExt, StreamExt};
use otak_cot::{CotTime, Detail, Event, Point};
use otak_proto::{ProtocolVersion, StreamDecoder, stream_encode};
use otak_server_core::{
    CotRouter, RouterConfig, ServerStore, TokenResponse, User, WebAuthConfig, web_auth_router,
};
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

fn sample_event(uid: &str) -> Event {
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("t");
    Event {
        version: "2.0".into(),
        uid: uid.into(),
        cot_type: "a-f-G-U-C".into(),
        how: "m-g".into(),
        time: now,
        start: now,
        stale: CotTime::from_unix_ms(1_700_000_300_000).expect("s"),
        point: Point {
            lat: 38.9,
            lon: -77.0,
            hae: 0.0,
            ce: 5.0,
            le: 5.0,
        },
        access: None,
        qos: None,
        opex: None,
        caveat: None,
        releaseable_to: None,
        detail: Detail::default(),
    }
}

#[tokio::test]
async fn password_grant_is_disabled_by_default() {
    let dir = TempDir::new().expect("tempdir");
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    let router = CotRouter::new(RouterConfig::default());
    let app = web_auth_router(WebAuthConfig::default(), store, router);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });

    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/oauth/token"))
        .body("grant_type=password&username=alice&password=pw")
        .send()
        .await
        .expect("req");
    assert_eq!(resp.status(), 403);
    srv.abort();
}

#[tokio::test]
async fn oauth_token_cookie_and_origin_checked_takproto_websocket() {
    let dir = TempDir::new().expect("tempdir");
    let store = ServerStore::open(dir.path().join("server.redb")).expect("store");
    store
        .upsert_user(&User {
            username: "alice".into(),
            secret: "s3cr3t".into(),
            groups: vec!["ops".into()],
            active: true,
        })
        .expect("user");

    let router = CotRouter::new(RouterConfig::default());
    let (peer_id, mut peer_rx) = router.register(["ops".into()]);
    let cfg = WebAuthConfig {
        allow_password_grant: true,
        jwt_secret: b"test-signing-key".to_vec(),
        token_ttl_secs: 3600,
        allowed_origins: vec!["https://webtak.example".into()],
        secure_cookie: true,
    };
    let app = web_auth_router(cfg, store, router.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });

    // 1. Obtain JWT + HttpOnly SameSite=Strict cookie
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("http://{addr}/oauth/token"))
        .body("grant_type=password&username=alice&password=s3cr3t")
        .send()
        .await
        .expect("token req");
    assert_eq!(resp.status(), 200);
    let set_cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("Set-Cookie header")
        .to_owned();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("Secure"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let tok: TokenResponse = resp.json().await.expect("json");
    assert_eq!(tok.token_type, "bearer");

    // 2. Disallowed Origin on /takproto/1 -> 403
    let mut bad_req = format!("ws://{addr}/takproto/1")
        .into_client_request()
        .expect("req");
    bad_req
        .headers_mut()
        .insert("Origin", HeaderValue::from_static("https://evil.example"));
    bad_req.headers_mut().insert(
        "Cookie",
        HeaderValue::from_str(&format!("access_token={}", tok.access_token)).expect("hdr"),
    );
    assert!(tokio_tungstenite::connect_async(bad_req).await.is_err());

    // 3. Allowed Origin + Cookie -> binary TAK v1 frame routed both ways
    let mut ok_req = format!("ws://{addr}/takproto/1")
        .into_client_request()
        .expect("req");
    ok_req
        .headers_mut()
        .insert("Origin", HeaderValue::from_static("https://webtak.example"));
    ok_req.headers_mut().insert(
        "Cookie",
        HeaderValue::from_str(&format!("access_token={}", tok.access_token)).expect("hdr"),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(ok_req)
        .await
        .expect("ws connect");

    // Client -> Router
    let frame = stream_encode(&sample_event("WS-IN-1"), ProtocolVersion::V1).expect("encode");
    ws.send(tokio_tungstenite::tungstenite::Message::Binary(
        frame.into(),
    ))
    .await
    .expect("ws send");
    let forwarded = timeout(Duration::from_secs(3), peer_rx.recv())
        .await
        .expect("timeout")
        .expect("peer_rx");
    assert_eq!(forwarded.uid, "WS-IN-1");

    // Router -> Client
    let _ = router.route_from(peer_id, &sample_event("WS-OUT-1"));
    let msg = timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("timeout out")
        .expect("some")
        .expect("ok");
    let tokio_tungstenite::tungstenite::Message::Binary(bin) = msg else {
        panic!("expected binary v1 frame");
    };
    let mut dec = StreamDecoder::new(ProtocolVersion::V1);
    dec.push(&bin);
    let decoded = dec.next().expect("frame").expect("valid");
    assert_eq!(decoded.event().uid, "WS-OUT-1");

    srv.abort();
}
