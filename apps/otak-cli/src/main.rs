//! `otak` command-line client.

use clap::{Parser, Subcommand};
use otak_cot::{CotTime, Event, Point, UNKNOWN};
use otak_net::{ConnectionConfig, Identity, ServerTls, TlsConfig};
use otak_proto::ProtocolVersion;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "otak",
    version,
    about = "Send and receive CoT over TAK streams and mesh"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the client version.
    Version,
    /// Send one event over a TCP or TLS stream.
    Send {
        /// Host:port of the server stream.
        #[arg(long)]
        to: String,
        /// `CoT` XML file to send. Mutually exclusive with the coordinate options.
        #[arg(long, conflicts_with_all = ["uid", "cot_type", "lat", "lon"])]
        xml: Option<PathBuf>,
        #[arg(long, required_unless_present = "xml")]
        uid: Option<String>,
        #[arg(long = "type", required_unless_present = "xml")]
        cot_type: Option<String>,
        #[arg(long, required_unless_present = "xml")]
        lat: Option<f64>,
        #[arg(long, required_unless_present = "xml")]
        lon: Option<f64>,
        /// Name expected in the server certificate (defaults to the address host).
        #[arg(long)]
        server_name: Option<String>,
        /// PEM CA certificate that signs the server certificate.
        #[arg(long)]
        ca: Option<PathBuf>,
        /// PEM client certificate for mutual TLS.
        #[arg(long, requires = "key")]
        cert: Option<PathBuf>,
        /// PEM client private key for mutual TLS.
        #[arg(long, requires = "cert")]
        key: Option<PathBuf>,
        /// PKCS#12 (.p12 / .pfx) client identity for mutual TLS.
        #[arg(long, conflicts_with_all = ["cert", "key"])]
        p12: Option<PathBuf>,
        /// Passphrase for the PKCS#12 identity file.
        #[arg(long, requires = "p12", default_value = "")]
        p12_pass: String,
        /// Seconds to wait for relayed events after sending.
        #[arg(long, default_value_t = 0)]
        wait: u64,
    },
    /// Send a `GeoChat` message and optionally print relayed chat.
    Chat {
        /// Host:port of the server stream.
        #[arg(long)]
        to: String,
        /// Message text.
        #[arg(long)]
        text: String,
        /// `All` for broadcast or a recipient UID for a direct message.
        #[arg(long, default_value = "All")]
        room: String,
        /// Callsign shown to recipients.
        #[arg(long, default_value = "OTAK")]
        sender: String,
        /// Sender UID used for direct-message attribution.
        #[arg(long, default_value = "otak-cli")]
        sender_uid: String,
        /// Name expected in the server certificate (defaults to the address host).
        #[arg(long)]
        server_name: Option<String>,
        /// PEM CA certificate that signs the server certificate.
        #[arg(long)]
        ca: Option<PathBuf>,
        /// PEM client certificate for mutual TLS.
        #[arg(long, requires = "key")]
        cert: Option<PathBuf>,
        /// PEM client private key for mutual TLS.
        #[arg(long, requires = "cert")]
        key: Option<PathBuf>,
        /// PKCS#12 (.p12 / .pfx) client identity for mutual TLS.
        #[arg(long, conflicts_with_all = ["cert", "key"])]
        p12: Option<PathBuf>,
        /// Passphrase for the PKCS#12 identity file.
        #[arg(long, requires = "p12", default_value = "")]
        p12_pass: String,
        /// Seconds to print relayed chat after sending.
        #[arg(long, default_value_t = 0)]
        watch: u64,
    },
    /// Accept one stream connection and print received events as XML.
    Listen {
        /// Address to bind, e.g. 0.0.0.0:8087.
        #[arg(long)]
        bind: SocketAddr,
        /// PEM server certificate. Enables TLS when set.
        #[arg(long, requires = "key")]
        cert: Option<PathBuf>,
        /// PEM server private key.
        #[arg(long, requires = "cert")]
        key: Option<PathBuf>,
        /// PEM CA for required client certificates.
        #[arg(long, requires = "cert")]
        client_ca: Option<PathBuf>,
    },
    /// Send and receive UDP multicast mesh datagrams.
    Mesh {
        /// Multicast group and port, e.g. 239.2.3.1:6969.
        #[arg(long)]
        join: SocketAddr,
        /// `CoT` XML file to send.
        #[arg(long)]
        send: Option<PathBuf>,
        /// Number of datagrams to receive before exiting.
        #[arg(long, default_value_t = 1)]
        count: u64,
        /// Send the datagram as v0 XML instead of TAK Protocol v1.
        #[arg(long)]
        v0: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    match runtime.block_on(run(cli.command)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("otak: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Version => {
            println!("otak {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::Send {
            to,
            xml,
            uid,
            cot_type,
            lat,
            lon,
            server_name,
            ca,
            cert,
            key,
            p12,
            p12_pass,
            wait,
        } => {
            send(
                to,
                xml,
                uid,
                cot_type,
                lat,
                lon,
                server_name,
                ca,
                cert,
                key,
                p12,
                p12_pass,
                wait,
            )
            .await
        }
        Command::Chat {
            to,
            text,
            room,
            sender,
            sender_uid,
            server_name,
            ca,
            cert,
            key,
            p12,
            p12_pass,
            watch,
        } => {
            chat(
                to,
                text,
                room,
                sender,
                sender_uid,
                server_name,
                ca,
                cert,
                key,
                p12,
                p12_pass,
                watch,
            )
            .await
        }
        Command::Listen {
            bind,
            cert,
            key,
            client_ca,
        } => listen(bind, cert, key, client_ca).await,
        Command::Mesh {
            join,
            send,
            count,
            v0,
        } => mesh(join, send, count, v0).await,
    }
}

fn event_from_file(path: &PathBuf) -> Result<Event, String> {
    let xml =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Event::from_xml(&xml).map_err(|error| format!("{}: {error}", path.display()))
}

fn tls(
    server_name: Option<String>,
    ca: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    p12: Option<PathBuf>,
    p12_pass: String,
) -> Option<TlsConfig> {
    if ca.is_none() && cert.is_none() && p12.is_none() {
        return None;
    }
    let identity = if let Some(path) = p12 {
        Some(Identity::Pkcs12 {
            path,
            passphrase: p12_pass,
        })
    } else if let (Some(cert_chain), Some(key)) = (cert, key) {
        Some(Identity::Pem { cert_chain, key })
    } else {
        None
    };
    Some(TlsConfig {
        server_name,
        ca,
        identity,
    })
}

#[expect(clippy::too_many_arguments, reason = "mirrors the send options")]
async fn chat(
    to: String,
    text: String,
    room: String,
    sender: String,
    sender_uid: String,
    server_name: Option<String>,
    ca: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    p12: Option<PathBuf>,
    p12_pass: String,
    watch: u64,
) -> Result<(), String> {
    let config = ConnectionConfig {
        address: to,
        tls: tls(server_name, ca, cert, key, p12, p12_pass),
    };
    let now = CotTime::now().map_err(|error| error.to_string())?;
    let event = otak_cot::geochat::message(&room, &sender, &sender_uid, &text, now);
    let mut connection = otak_net::connect(&config)
        .await
        .map_err(|error| error.to_string())?;
    connection
        .handshake(std::time::Duration::from_millis(900))
        .await
        .map_err(|error| error.to_string())?;
    connection
        .send(&event)
        .await
        .map_err(|error| error.to_string())?;
    if watch > 0 {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(watch);
        while tokio::time::Instant::now() < deadline {
            let Ok(payload) = tokio::time::timeout_at(deadline, connection.next()).await else {
                break;
            };
            let payload = payload.map_err(|error| error.to_string())?;
            let event = payload.into_event();
            if event.cot_type == "b-t-f" {
                println!("{}", event.to_xml());
            }
        }
    }
    connection.close().await.map_err(|error| error.to_string())
}

#[expect(clippy::too_many_arguments, reason = "command options")]
async fn send(
    to: String,
    xml: Option<PathBuf>,
    uid: Option<String>,
    cot_type: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
    server_name: Option<String>,
    ca: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    p12: Option<PathBuf>,
    p12_pass: String,
    wait: u64,
) -> Result<(), String> {
    let event = if let Some(path) = xml {
        event_from_file(&path)?
    } else {
        let time = CotTime::now().map_err(|error| error.to_string())?;
        Event::builder(&uid.unwrap_or_default(), &cot_type.unwrap_or_default())
            .time(time)
            .point(Point {
                lat: lat.unwrap_or_default(),
                lon: lon.unwrap_or_default(),
                hae: UNKNOWN,
                ce: UNKNOWN,
                le: UNKNOWN,
            })
            .build()
            .map_err(|error| error.to_string())?
    };
    let tls = tls(server_name, ca, cert, key, p12, p12_pass);
    let mut connection = otak_net::connect(&ConnectionConfig { address: to, tls })
        .await
        .map_err(|error| error.to_string())?;
    connection
        .handshake(std::time::Duration::from_millis(800))
        .await
        .map_err(|error| error.to_string())?;
    connection
        .send(&event)
        .await
        .map_err(|error| error.to_string())?;
    if wait == 0 {
        // TAK Server drops in-flight data on an immediate close; allow it to consume the frame.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    if wait > 0 {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(wait);
        while let Ok(Ok(payload)) = tokio::time::timeout_at(deadline, connection.next()).await {
            println!("{}", payload.event().to_xml());
        }
    }
    connection.close().await.map_err(|error| error.to_string())
}

async fn listen(
    bind: SocketAddr,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    client_ca: Option<PathBuf>,
) -> Result<(), String> {
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|error| error.to_string())?;
    let mut connection = match (cert, key) {
        (Some(cert_chain), Some(key)) => {
            let tls = ServerTls {
                cert_chain,
                key,
                client_ca,
            };
            otak_net::accept(&listener, &tls)
                .await
                .map_err(|error| error.to_string())?
        }
        _ => otak_net::accept_plain(&listener)
            .await
            .map_err(|error| error.to_string())?,
    };
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(20), connection.next()).await {
            Err(_) => {
                connection.ping().await.map_err(|error| error.to_string())?;
            }
            Ok(Ok(payload)) => println!("{}", payload.event().to_xml()),
            Ok(Err(error)) => return Err(error.to_string()),
        }
    }
}

async fn mesh(join: SocketAddr, send: Option<PathBuf>, count: u64, v0: bool) -> Result<(), String> {
    let socket = tokio::net::UdpSocket::bind(if join.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .await
    .map_err(|error| error.to_string())?;
    match join.ip() {
        std::net::IpAddr::V4(group) => socket
            .join_multicast_v4(group, std::net::Ipv4Addr::UNSPECIFIED)
            .map_err(|error| error.to_string())?,
        std::net::IpAddr::V6(group) => socket
            .join_multicast_v6(&group, 0)
            .map_err(|error| error.to_string())?,
    }
    if let Some(path) = send {
        let event = event_from_file(&path)?;
        let version = if v0 {
            ProtocolVersion::V0
        } else {
            ProtocolVersion::V1
        };
        let datagram =
            otak_proto::mesh_encode(&event, version).map_err(|error| error.to_string())?;
        socket
            .send_to(&datagram, join)
            .await
            .map_err(|error| error.to_string())?;
    }
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut seen = 0;
    while seen < count {
        let (read, _) = socket
            .recv_from(&mut buffer)
            .await
            .map_err(|error| error.to_string())?;
        match otak_proto::mesh_decode(&buffer[..read]) {
            Ok(payload) => {
                println!("{}", payload.event().to_xml());
                seen += 1;
            }
            Err(error) => eprintln!("otak: dropped datagram: {error}"),
        }
    }
    Ok(())
}
