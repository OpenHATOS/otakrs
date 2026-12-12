use crate::client::{Connection, Role};
use crate::config::ServerTls;
use crate::error::NetError;
use crate::tls;
use otak_cot::CotTime;
use otak_proto::ServerNegotiator;
use tokio::net::TcpListener;

async fn greet(connection: &mut Connection) -> Result<(), NetError> {
    let now = CotTime::now().unwrap_or(CotTime::UNIX_EPOCH);
    let greeting = otak_proto::takp_v("otak-server", &[0, 1], now);
    connection.send(&greeting).await
}

/// Accept a plain TCP connection, send the version greeting and drive negotiation.
///
/// # Errors
/// Returns an I/O error.
pub async fn accept_plain(listener: &TcpListener) -> Result<Connection, NetError> {
    let (tcp, _peer) = listener.accept().await?;
    tcp.set_nodelay(true)?;
    let mut connection = Connection::new(
        Box::new(tcp),
        Role::Server(ServerNegotiator::new(&[0, 1], "otak-server")),
        "otak-server".into(),
    );
    greet(&mut connection).await?;
    Ok(connection)
}

/// Accept one connection, send the version greeting and drive negotiation.
///
/// # Errors
/// Returns a TLS or I/O error.
pub async fn accept(listener: &TcpListener, config: &ServerTls) -> Result<Connection, NetError> {
    let (tcp, _peer) = listener.accept().await?;
    tcp.set_nodelay(true)?;
    let stream: Box<dyn crate::client::AsyncReadWrite + Unpin + Send> = {
        let server = tls::server(config)?;
        Box::new(tokio_rustls::TlsAcceptor::from(server).accept(tcp).await?)
    };
    let mut connection = Connection::new(
        stream,
        Role::Server(ServerNegotiator::new(&[0, 1], "otak-server")),
        "otak-server".into(),
    );
    greet(&mut connection).await?;
    Ok(connection)
}
