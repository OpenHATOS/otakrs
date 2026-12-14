use crate::config::MeshConfig;
use crate::error::NetError;
use otak_cot::Event;
use otak_proto::{Payload, ProtocolVersion, mesh_decode, mesh_encode};
use socket2::{Domain, Protocol, Socket, Type};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use tokio::net::UdpSocket;

/// Maximum IPv4 UDP datagram payload size.
const MAX_DATAGRAM_BYTES: usize = 65_535;

/// One UDP multicast mesh socket for TAK SA and `CoT` datagrams.
pub struct MeshSocket {
    socket: UdpSocket,
    target: SocketAddrV4,
    send_version: ProtocolVersion,
}

impl MeshSocket {
    /// Bind a UDP socket, join the configured IPv4 multicast group, and apply mesh options.
    ///
    /// Must be called from within a Tokio runtime context.
    ///
    /// # Errors
    /// Returns [`NetError::Io`] if `config.group` is not an IPv4 multicast address or if socket
    /// creation, binding, or multicast configuration fails.
    pub fn bind(config: &MeshConfig) -> Result<Self, NetError> {
        if !config.group.is_multicast() {
            return Err(NetError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mesh group must be an IPv4 multicast address",
            )));
        }

        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.set_nonblocking(true)?;

        let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, config.port);
        socket.bind(&bind_addr.into())?;

        let bound_port = socket
            .local_addr()?
            .as_socket_ipv4()
            .ok_or_else(|| io::Error::other("bound mesh socket is not IPv4"))?
            .port();

        if !config.interface.is_unspecified() {
            socket.set_multicast_if_v4(&config.interface)?;
        }

        let std_socket: std::net::UdpSocket = socket.into();
        let socket = UdpSocket::from_std(std_socket)?;
        socket.join_multicast_v4(config.group, config.interface)?;
        socket.set_multicast_loop_v4(config.multicast_loop)?;
        socket.set_multicast_ttl_v4(config.ttl)?;

        Ok(Self {
            socket,
            target: SocketAddrV4::new(config.group, bound_port),
            send_version: config.send_version,
        })
    }

    /// Local address the UDP socket is bound to.
    ///
    /// # Errors
    /// Returns [`NetError::Io`] if querying the local socket address fails.
    pub fn local_addr(&self) -> Result<SocketAddr, NetError> {
        Ok(self.socket.local_addr()?)
    }

    /// Configured IPv4 multicast group address.
    #[must_use]
    pub fn group(&self) -> Ipv4Addr {
        *self.target.ip()
    }

    /// Multicast group and port datagrams are sent to.
    #[must_use]
    pub fn target(&self) -> SocketAddrV4 {
        self.target
    }

    /// Default protocol version used by [`Self::send`].
    #[must_use]
    pub fn send_version(&self) -> ProtocolVersion {
        self.send_version
    }

    /// Encode and send one event using the configured `send_version`.
    ///
    /// # Errors
    /// Returns a framing or I/O error if encoding or sending the datagram fails.
    pub async fn send(&self, event: &Event) -> Result<(), NetError> {
        self.send_with_version(event, self.send_version).await
    }

    /// Encode and send one event using an explicit protocol version.
    ///
    /// # Errors
    /// Returns a framing or I/O error if encoding or sending the datagram fails.
    pub async fn send_with_version(
        &self,
        event: &Event,
        version: ProtocolVersion,
    ) -> Result<(), NetError> {
        let datagram = mesh_encode(event, version)?;
        self.socket.send_to(&datagram, self.target).await?;
        Ok(())
    }

    /// Receive and decode the next mesh datagram (v0, v1, or bare XML).
    ///
    /// # Errors
    /// Returns a framing or I/O error if receiving or decoding the datagram fails.
    pub async fn recv(&self) -> Result<(Payload, SocketAddr), NetError> {
        let mut buf = vec![0_u8; MAX_DATAGRAM_BYTES];
        let (len, from) = self.socket.recv_from(&mut buf).await?;
        let payload = mesh_decode(&buf[..len])?;
        Ok((payload, from))
    }
}
