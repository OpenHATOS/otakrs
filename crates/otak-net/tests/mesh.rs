use otak_cot::Event;
use otak_net::{DEFAULT_MESH_GROUP, DEFAULT_MESH_PORT, MeshConfig, MeshSocket, NetError};
use otak_proto::{Payload, ProtocolVersion};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;
use tokio::net::UdpSocket;

fn sa() -> Event {
    let xml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/cot/atak_sa.xml"
    ))
    .unwrap();
    Event::from_xml(&xml).unwrap()
}

#[test]
fn default_mesh_config_uses_tak_sa_group_and_port() {
    let config = MeshConfig::default();
    assert_eq!(DEFAULT_MESH_GROUP, Ipv4Addr::new(239, 2, 3, 1));
    assert_eq!(DEFAULT_MESH_PORT, 6969);
    assert_eq!(config.group, Ipv4Addr::new(239, 2, 3, 1));
    assert_eq!(config.port, 6969);
    assert_eq!(config.interface, Ipv4Addr::UNSPECIFIED);
    assert_eq!(config.send_version, ProtocolVersion::V1);
    assert!(config.multicast_loop);
    assert_eq!(config.ttl, 1);
}

#[tokio::test]
async fn rejects_non_multicast_group() {
    let config = MeshConfig {
        group: Ipv4Addr::LOCALHOST,
        port: 0,
        ..MeshConfig::default()
    };
    let result = MeshSocket::bind(&config);
    assert!(matches!(result, Err(NetError::Io(_))));
}

#[tokio::test]
async fn loopback_multicast_v0_and_v1_roundtrip() {
    let event = sa();
    let recv_config = MeshConfig {
        group: DEFAULT_MESH_GROUP,
        port: 0,
        interface: Ipv4Addr::LOCALHOST,
        send_version: ProtocolVersion::V1,
        multicast_loop: true,
        ttl: 1,
    };
    let receiver = MeshSocket::bind(&recv_config).unwrap();
    let port = receiver.target().port();
    assert_eq!(receiver.group(), DEFAULT_MESH_GROUP);

    let send_config = MeshConfig {
        port,
        ..recv_config
    };
    let sender = MeshSocket::bind(&send_config).unwrap();
    assert_eq!(sender.send_version(), ProtocolVersion::V1);

    sender
        .send_with_version(&event, ProtocolVersion::V0)
        .await
        .unwrap();
    let (payload_v0, _) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
        .await
        .expect("timed out waiting for v0 mesh datagram")
        .unwrap();
    assert!(matches!(payload_v0, Payload::Xml(_)));
    assert_eq!(payload_v0.event().uid, event.uid);

    sender.send(&event).await.unwrap();
    let (payload_v1, _) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
        .await
        .expect("timed out waiting for v1 mesh datagram")
        .unwrap();
    assert!(matches!(payload_v1, Payload::Proto(_)));
    assert_eq!(payload_v1.event().uid, event.uid);
}

#[tokio::test]
async fn loopback_multicast_accepts_bare_xml() {
    let event = sa();
    let receiver = MeshSocket::bind(&MeshConfig {
        group: DEFAULT_MESH_GROUP,
        port: 0,
        interface: Ipv4Addr::LOCALHOST,
        send_version: ProtocolVersion::V1,
        multicast_loop: true,
        ttl: 1,
    })
    .unwrap();

    let raw_sender = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    raw_sender.set_multicast_loop_v4(true).unwrap();
    raw_sender
        .send_to(event.to_xml().as_bytes(), receiver.target())
        .await
        .unwrap();

    let (payload, _) = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
        .await
        .expect("timed out waiting for bare XML mesh datagram")
        .unwrap();
    assert!(matches!(payload, Payload::Xml(_)));
    assert_eq!(payload.event().uid, event.uid);
}
