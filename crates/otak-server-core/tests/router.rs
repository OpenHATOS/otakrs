use otak_cot::{CotTime, Detail, Event, Point};
use otak_net::{ConnectionConfig, Identity, ServerTls, TlsConfig, connect};
use otak_proto::ProtocolVersion;
use otak_server_core::{CotRouter, RouterConfig, SlowClientPolicy};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
};
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::time::timeout;

fn sample_event(uid: &str) -> Event {
    let now = CotTime::from_unix_ms(1_700_000_000_000).expect("time");
    Event {
        version: "2.0".into(),
        uid: uid.into(),
        cot_type: "a-f-G-U-C".into(),
        how: "m-g".into(),
        time: now,
        start: now,
        stale: CotTime::from_unix_ms(1_700_000_300_000).expect("stale"),
        point: Point {
            lat: 38.8977,
            lon: -77.0365,
            hae: 10.0,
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

#[test]
fn group_filtered_fan_out_isolates_disjoint_groups() {
    let router = CotRouter::new(RouterConfig::default());
    let (alpha1, mut rx_a1) = router.register(["alpha".into()]);
    let (_alpha2, mut rx_a2) = router.register(["alpha".into(), "shared".into()]);
    let (_bravo, mut rx_b) = router.register(["bravo".into()]);

    let ev = sample_event("ALPHA-1");
    let report = router.route_from(alpha1, &ev);
    assert_eq!(report.delivered, 1);
    assert_eq!(report.dropped, 0);
    assert_eq!(report.disconnected, 0);

    assert_eq!(rx_a2.try_recv().expect("alpha2 receives").uid, "ALPHA-1");
    assert!(rx_a1.try_recv().is_err(), "sender does not receive echo");
    assert!(rx_b.try_recv().is_err(), "disjoint group isolated");
}

#[test]
fn slow_client_backpressure_drop_newest_and_disconnect() {
    // 1. DropNewest
    let drop_router = CotRouter::new(RouterConfig {
        max_client_queue: 1,
        slow_client_policy: SlowClientPolicy::DropNewest,
    });
    let (sender, _rx_s) = drop_router.register(["__ANON__".into()]);
    let (_slow, mut rx_slow) = drop_router.register(["__ANON__".into()]);

    assert_eq!(
        drop_router
            .route_from(sender, &sample_event("EV-1"))
            .delivered,
        1
    );
    let r2 = drop_router.route_from(sender, &sample_event("EV-2"));
    assert_eq!(r2.delivered, 0);
    assert_eq!(r2.dropped, 1);
    assert_eq!(drop_router.client_count(), 2);
    assert_eq!(rx_slow.try_recv().expect("first kept").uid, "EV-1");

    // 2. Disconnect
    let evict_router = CotRouter::new(RouterConfig {
        max_client_queue: 1,
        slow_client_policy: SlowClientPolicy::Disconnect,
    });
    let (sender, _rx_s) = evict_router.register(["__ANON__".into()]);
    let (_slow, mut rx_slow) = evict_router.register(["__ANON__".into()]);

    assert_eq!(
        evict_router
            .route_from(sender, &sample_event("EV-1"))
            .delivered,
        1
    );
    let r2 = evict_router.route_from(sender, &sample_event("EV-2"));
    assert_eq!(r2.disconnected, 1);
    assert_eq!(evict_router.client_count(), 1);
    assert_eq!(rx_slow.try_recv().expect("buffered item").uid, "EV-1");
    assert!(rx_slow.blocking_recv().is_none(), "evicted channel closed");
}

#[tokio::test]
async fn insecure_tcp_router_negotiates_v1_routes_events_and_pongs() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let router = CotRouter::new(RouterConfig::default());
    let server = tokio::spawn(async move {
        let _ = router
            .serve_insecure_tcp(listener, vec!["__ANON__".into()])
            .await;
    });

    let cfg = ConnectionConfig {
        address: addr.to_string(),
        tls: None,
    };
    let mut c1 = connect(&cfg).await.expect("c1");
    let mut c2 = connect(&cfg).await.expect("c2");
    assert_eq!(
        c1.handshake(Duration::from_secs(2)).await.expect("hs c1"),
        ProtocolVersion::V1
    );
    assert_eq!(
        c2.handshake(Duration::from_secs(2)).await.expect("hs c2"),
        ProtocolVersion::V1
    );

    c1.send(&sample_event("TCP-1")).await.expect("send 1");
    let received = timeout(Duration::from_secs(3), c2.next())
        .await
        .expect("timeout")
        .expect("next");
    assert_eq!(received.event().uid, "TCP-1");
    assert_eq!(c2.version(), ProtocolVersion::V1);

    c1.ping().await.expect("send ping");
    c2.send(&sample_event("TCP-2")).await.expect("send 2");
    let received2 = timeout(Duration::from_secs(3), c1.next())
        .await
        .expect("timeout 2")
        .expect("next 2");
    assert_eq!(received2.event().uid, "TCP-2");
    assert_eq!(c1.version(), ProtocolVersion::V1);

    server.abort();
}

#[tokio::test]
async fn mtls_router_authenticates_clients_and_routes_events() {
    let dir = TempDir::new().expect("tempdir");
    let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("ca key");
    let mut ca_params = CertificateParams::default();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let mut ca_dn = DistinguishedName::new();
    ca_dn.push(DnType::CommonName, "OTAK-Test-CA");
    ca_params.distinguished_name = ca_dn;
    let ca_cert = ca_params.self_signed(&ca_key).expect("ca cert");
    let issuer = Issuer::new(ca_params, ca_key);

    let server_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("srv key");
    let server_params = CertificateParams::new(vec!["localhost".into()]).expect("srv params");
    let server_cert = server_params
        .signed_by(&server_key, &issuer)
        .expect("srv cert");

    let client_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("cli key");
    let mut client_params = CertificateParams::default();
    let mut cli_dn = DistinguishedName::new();
    cli_dn.push(DnType::CommonName, "alice");
    client_params.distinguished_name = cli_dn;
    let client_cert = client_params
        .signed_by(&client_key, &issuer)
        .expect("cli cert");

    let ca_path = dir.path().join("ca.pem");
    let srv_cert_path = dir.path().join("srv.pem");
    let srv_key_path = dir.path().join("srv.key");
    let cli_cert_path = dir.path().join("cli.pem");
    let cli_key_path = dir.path().join("cli.key");
    std::fs::write(&ca_path, ca_cert.pem()).expect("write ca");
    std::fs::write(&srv_cert_path, server_cert.pem()).expect("write srv cert");
    std::fs::write(&srv_key_path, server_key.serialize_pem()).expect("write srv key");
    std::fs::write(&cli_cert_path, client_cert.pem()).expect("write cli cert");
    std::fs::write(&cli_key_path, client_key.serialize_pem()).expect("write cli key");

    let server_tls = ServerTls {
        cert_chain: srv_cert_path,
        key: srv_key_path,
        client_ca: Some(ca_path.clone()),
    };
    let client_cfg = ConnectionConfig {
        address: String::new(),
        tls: Some(TlsConfig {
            server_name: Some("localhost".into()),
            ca: Some(ca_path),
            identity: Some(Identity::Pem {
                cert_chain: cli_cert_path,
                key: cli_key_path,
            }),
        }),
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let router = CotRouter::new(RouterConfig::default());
    let server = tokio::spawn(async move {
        let _ = router
            .serve_mtls(listener, server_tls, vec!["__ANON__".into()])
            .await;
    });

    let mut cfg = client_cfg;
    cfg.address = addr.to_string();
    let mut c1 = connect(&cfg).await.expect("mtls c1");
    let mut c2 = connect(&cfg).await.expect("mtls c2");
    assert_eq!(
        c1.handshake(Duration::from_secs(2)).await.expect("hs c1"),
        ProtocolVersion::V1
    );
    assert_eq!(
        c2.handshake(Duration::from_secs(2)).await.expect("hs c2"),
        ProtocolVersion::V1
    );

    c1.send(&sample_event("MTLS-1")).await.expect("send");
    let received = timeout(Duration::from_secs(3), c2.next())
        .await
        .expect("timeout")
        .expect("next");
    assert_eq!(received.event().uid, "MTLS-1");
    assert_eq!(c2.version(), ProtocolVersion::V1);

    server.abort();
}
