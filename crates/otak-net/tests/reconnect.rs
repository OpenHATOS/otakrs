use otak_cot::Event;
use otak_net::{
    BackoffConfig, ConnectionConfig, KeepaliveConfig, ReconnectConfig, ReconnectingClient,
    accept_plain,
};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;
use tokio::net::{TcpListener, TcpSocket};

fn sa() -> Event {
    let xml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    ))
    .unwrap();
    Event::from_xml(&xml).unwrap()
}

fn bind_reusable(addr: SocketAddr) -> TcpListener {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_reuseaddr(true).unwrap();
    socket.bind(addr).unwrap();
    socket.listen(16).unwrap()
}

#[test]
fn backoff_grows_exponentially_and_clamps_to_max() {
    let deterministic = BackoffConfig {
        initial: Duration::from_millis(50),
        max: Duration::from_millis(300),
        factor: 2,
        jitter_percent: 0,
    };
    assert_eq!(
        deterministic.delay_for_attempt(0),
        Duration::from_millis(50)
    );
    assert_eq!(
        deterministic.delay_for_attempt(1),
        Duration::from_millis(100)
    );
    assert_eq!(
        deterministic.delay_for_attempt(2),
        Duration::from_millis(200)
    );
    assert_eq!(
        deterministic.delay_for_attempt(3),
        Duration::from_millis(300)
    );
    assert_eq!(
        deterministic.delay_for_attempt(10),
        Duration::from_millis(300)
    );

    let jittered = BackoffConfig {
        jitter_percent: 20,
        ..deterministic
    };
    let delay = jittered.delay_for_attempt(1);
    assert!(delay >= Duration::from_millis(80));
    assert!(delay <= Duration::from_millis(120));
}

#[tokio::test]
async fn reconnects_after_server_restart() {
    let listener1 = bind_reusable(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)));
    let addr = listener1.local_addr().unwrap();

    let server1 = tokio::spawn(async move {
        let mut conn = accept_plain(&listener1).await.unwrap();
        let received = conn.next().await.unwrap();
        assert_eq!(received.event().uid, "ANDROID-35482910482910");
        conn.send(&sa()).await.unwrap();
        drop(conn);
        drop(listener1);
    });

    let config = ReconnectConfig {
        connection: ConnectionConfig {
            address: addr.to_string(),
            tls: None,
        },
        backoff: BackoffConfig {
            initial: Duration::from_millis(20),
            max: Duration::from_millis(100),
            factor: 2,
            jitter_percent: 0,
        },
        keepalive: None,
    };

    let mut client = ReconnectingClient::connect(config).await.unwrap();
    assert!(client.is_connected());
    assert_eq!(client.reconnect_count(), 0);

    client.send(&sa()).await.unwrap();
    let first = client.next().await.unwrap();
    assert_eq!(first.event().uid, "ANDROID-35482910482910");
    server1.await.unwrap();

    // Wait briefly to ensure the client sees the EOF from server1, then start server2 on the same port.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let listener2 = bind_reusable(addr);
    let server2 = tokio::spawn(async move {
        let mut conn = accept_plain(&listener2).await.unwrap();
        conn.send(&sa()).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_millis(200), conn.next()).await;
    });

    let second = tokio::time::timeout(Duration::from_secs(3), client.next())
        .await
        .expect("timed out waiting for reconnect")
        .unwrap();
    assert_eq!(second.event().uid, "ANDROID-35482910482910");
    assert!(client.reconnect_count() >= 1);
    server2.await.unwrap();
}

#[tokio::test]
async fn keepalive_survives_healthy_pong_and_reconnects_on_pong_timeout() {
    // 1. Healthy server answers pings with pongs; session stays alive without reconnecting.
    let healthy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let healthy_addr = healthy_listener.local_addr().unwrap();

    let healthy_server = tokio::spawn(async move {
        let mut conn = accept_plain(&healthy_listener).await.unwrap();
        // Read and answer keepalive pings for multiple intervals, then send an event.
        let _ = tokio::time::timeout(Duration::from_millis(120), async {
            while conn.next().await.is_ok() {}
        })
        .await;
        conn.send(&sa()).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_millis(150), conn.next()).await;
    });

    let mut healthy_client = ReconnectingClient::connect(ReconnectConfig {
        connection: ConnectionConfig {
            address: healthy_addr.to_string(),
            tls: None,
        },
        backoff: BackoffConfig {
            initial: Duration::from_millis(10),
            max: Duration::from_millis(50),
            factor: 2,
            jitter_percent: 0,
        },
        keepalive: Some(KeepaliveConfig {
            ping_interval: Duration::from_millis(30),
            pong_timeout: Duration::from_millis(80),
        }),
    })
    .await
    .unwrap();

    let payload = tokio::time::timeout(Duration::from_secs(2), healthy_client.next())
        .await
        .expect("timed out waiting for healthy keepalive payload")
        .unwrap();
    assert_eq!(payload.event().uid, "ANDROID-35482910482910");
    assert_eq!(healthy_client.reconnect_count(), 0);
    healthy_server.await.unwrap();

    // 2. Silent server ignores pings; client detects pong timeout and reconnects to second accept.
    let timeout_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let timeout_addr = timeout_listener.local_addr().unwrap();

    let timeout_server = tokio::spawn(async move {
        // First connection accepts TCP but never responds to pings.
        let (_silent_stream, _) = timeout_listener.accept().await.unwrap();
        // Second connection negotiates normally and sends an SA event.
        let mut conn2 = accept_plain(&timeout_listener).await.unwrap();
        conn2.send(&sa()).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_millis(200), conn2.next()).await;
    });

    let mut timeout_client = ReconnectingClient::connect(ReconnectConfig {
        connection: ConnectionConfig {
            address: timeout_addr.to_string(),
            tls: None,
        },
        backoff: BackoffConfig {
            initial: Duration::from_millis(10),
            max: Duration::from_millis(50),
            factor: 2,
            jitter_percent: 0,
        },
        keepalive: Some(KeepaliveConfig {
            ping_interval: Duration::from_millis(25),
            pong_timeout: Duration::from_millis(50),
        }),
    })
    .await
    .unwrap();

    let recovered = tokio::time::timeout(Duration::from_secs(2), timeout_client.next())
        .await
        .expect("timed out waiting for pong-timeout reconnect")
        .unwrap();
    assert_eq!(recovered.event().uid, "ANDROID-35482910482910");
    assert!(timeout_client.reconnect_count() >= 1);
    timeout_server.await.unwrap();
}
