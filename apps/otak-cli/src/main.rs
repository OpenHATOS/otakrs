//! `otak` command-line client.

mod config;
mod output;

use clap::{ArgAction, Parser, Subcommand};
use config::FileConfig;
use otak_cot::{CotTime, Event, Point, UNKNOWN};
use otak_net::{
    ConnectionConfig, DEFAULT_MESH_GROUP, DEFAULT_MESH_PORT, Identity, MeshConfig, MeshSocket,
    ServerTls, TlsConfig,
};
use otak_proto::ProtocolVersion;
use output::{OutputFormat, format_event};
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::process::ExitCode;
use tracing::debug;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "otak",
    version,
    about = "Send and receive CoT over TAK streams and mesh"
)]
struct Cli {
    /// Path to a CLI configuration file.
    #[arg(long, global = true, env = "OTAK_CONFIG")]
    config: Option<PathBuf>,
    /// Output format for printed events (`xml`, `json`, or `line`).
    #[arg(short, long, global = true, value_enum)]
    format: Option<OutputFormat>,
    /// Increase diagnostic logging verbosity (`-v` info, `-vv` debug, `-vvv` trace).
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,
    /// Host:port of the target TAK server stream.
    #[arg(long, global = true)]
    to: Option<String>,
    /// Name expected in the server certificate (defaults to the address host).
    #[arg(long, global = true)]
    server_name: Option<String>,
    /// PEM CA certificate that signs the server certificate.
    #[arg(long, global = true)]
    ca: Option<PathBuf>,
    /// PKCS#12 (.p12 / .pfx) client identity for mutual TLS.
    #[arg(long, global = true)]
    p12: Option<PathBuf>,
    /// Passphrase for the PKCS#12 identity file.
    #[arg(long, global = true)]
    p12_pass: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the client version.
    Version,
    /// Send one event over a TCP, TLS, or UDP multicast mesh transport.
    Send {
        /// `CoT` XML file to send (use `-` for stdin). Mutually exclusive with `--stdin` and coordinate flags.
        #[arg(long, conflicts_with_all = ["stdin", "uid", "cot_type", "lat", "lon"])]
        xml: Option<PathBuf>,
        /// Read `CoT` XML from standard input.
        #[arg(long, conflicts_with_all = ["xml", "uid", "cot_type", "lat", "lon"])]
        stdin: bool,
        #[arg(long, required_unless_present_any = ["xml", "stdin"])]
        uid: Option<String>,
        #[arg(long = "type", required_unless_present_any = ["xml", "stdin"])]
        cot_type: Option<String>,
        #[arg(long, required_unless_present_any = ["xml", "stdin"])]
        lat: Option<f64>,
        #[arg(long, required_unless_present_any = ["xml", "stdin"])]
        lon: Option<f64>,
        /// Optional callsign for events built from flags.
        #[arg(long, conflicts_with_all = ["xml", "stdin"])]
        callsign: Option<String>,
        /// Send over IPv4 UDP multicast mesh (e.g. `239.2.3.1:6969`) instead of TCP/TLS.
        #[arg(long, conflicts_with_all = ["to", "ca", "cert", "key", "p12", "p12_pass", "server_name"])]
        mesh: Option<SocketAddrV4>,
        /// Local IPv4 interface address for multicast mesh egress.
        #[arg(long, default_value_t = Ipv4Addr::UNSPECIFIED, requires = "mesh")]
        interface: Ipv4Addr,
        /// Send mesh datagrams as v0 XML instead of TAK Protocol v1.
        #[arg(long, requires = "mesh")]
        v0: bool,
        /// PEM client certificate for mutual TLS.
        #[arg(long, requires = "key", conflicts_with = "p12")]
        cert: Option<PathBuf>,
        /// PEM client private key for mutual TLS.
        #[arg(long, requires = "cert", conflicts_with = "p12")]
        key: Option<PathBuf>,
        /// Seconds to wait for relayed events after sending.
        #[arg(long, default_value_t = 0)]
        wait: u64,
    },
    /// Send a `GeoChat` message and optionally print relayed chat.
    Chat {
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
        /// PEM client certificate for mutual TLS.
        #[arg(long, requires = "key", conflicts_with = "p12")]
        cert: Option<PathBuf>,
        /// PEM client private key for mutual TLS.
        #[arg(long, requires = "cert", conflicts_with = "p12")]
        key: Option<PathBuf>,
        /// Seconds to print relayed chat after sending.
        #[arg(long, default_value_t = 0)]
        watch: u64,
    },
    /// Listen for `CoT` events over a TCP/TLS stream or UDP multicast mesh and print them.
    Listen {
        /// Address to bind as a listener, e.g. 0.0.0.0:8087.
        #[arg(long, conflicts_with_all = ["to", "mesh"])]
        bind: Option<SocketAddr>,
        /// Listen on an IPv4 UDP multicast mesh group, e.g. `239.2.3.1:6969`.
        #[arg(long, conflicts_with_all = ["bind", "to"])]
        mesh: Option<SocketAddrV4>,
        /// Local IPv4 interface address for multicast mesh membership.
        #[arg(long, default_value_t = Ipv4Addr::UNSPECIFIED, requires = "mesh")]
        interface: Ipv4Addr,
        /// PEM certificate (server cert with `--bind`, or client cert with `--to`).
        #[arg(long, requires = "key")]
        cert: Option<PathBuf>,
        /// PEM private key (server key with `--bind`, or client key with `--to`).
        #[arg(long, requires = "cert")]
        key: Option<PathBuf>,
        /// PEM CA for required client certificates (with `--bind`).
        #[arg(long, requires = "bind")]
        client_ca: Option<PathBuf>,
        /// Only print events whose `CoT` type starts with this prefix (e.g. `a-f`, `b-t-f`).
        #[arg(long = "type")]
        filter_type: Option<String>,
        /// Only print events with this exact UID.
        #[arg(long = "uid")]
        filter_uid: Option<String>,
        /// Exit after printing this many matching events.
        #[arg(long)]
        count: Option<u64>,
    },
    /// Join the UDP multicast mesh, send periodic self-SA, and print peers.
    Mesh {
        /// Multicast group and port, e.g. `239.2.3.1:6969`.
        #[arg(long, default_value_t = SocketAddrV4::new(DEFAULT_MESH_GROUP, DEFAULT_MESH_PORT))]
        join: SocketAddrV4,
        /// Local IPv4 interface address for multicast membership and egress.
        #[arg(long, default_value_t = Ipv4Addr::UNSPECIFIED)]
        interface: Ipv4Addr,
        /// Optional one-shot `CoT` XML file to send on join.
        #[arg(long)]
        send: Option<PathBuf>,
        /// Self UID for periodic SA announcements (e.g. `OTAK-1`).
        #[arg(long)]
        uid: Option<String>,
        /// Callsign advertised in periodic self-SA events.
        #[arg(long, default_value = "OTAK")]
        callsign: String,
        /// Latitude advertised in periodic self-SA events.
        #[arg(long, default_value_t = 0.0)]
        lat: f64,
        /// Longitude advertised in periodic self-SA events.
        #[arg(long, default_value_t = 0.0)]
        lon: f64,
        /// Interval in milliseconds between periodic self-SA broadcasts.
        #[arg(long, default_value_t = 5000)]
        interval_ms: u64,
        /// Number of peer datagrams to print before exiting (omit to run indefinitely).
        #[arg(long)]
        count: Option<u64>,
        /// Send datagrams as v0 XML instead of TAK Protocol v1.
        #[arg(long)]
        v0: bool,
    },
    /// Probe TAK ports, negotiated protocol version, and server version.
    Probe {
        /// Target hostname or IP address to probe.
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Ports to probe (comma-separated).
        #[arg(long, value_delimiter = ',', default_values_t = [8087_u16, 8088, 8089, 8443, 8446])]
        ports: Vec<u16>,
        /// Ports that expect TLS (comma-separated).
        #[arg(long, value_delimiter = ',', default_values_t = [8089_u16, 8443, 8446])]
        tls_ports: Vec<u16>,
        /// Per-port connect and handshake timeout in milliseconds.
        #[arg(long, default_value_t = 1000)]
        timeout_ms: u64,
        /// PEM client certificate for mutual TLS probes.
        #[arg(long, requires = "key", conflicts_with = "p12")]
        cert: Option<PathBuf>,
        /// PEM client private key for mutual TLS probes.
        #[arg(long, requires = "cert", conflicts_with = "p12")]
        key: Option<PathBuf>,
    },
    /// Build or inspect TAK data packages (`.zip`).
    Datapkg {
        #[command(subcommand)]
        action: DatapkgCommand,
    },
    /// Enroll for a client certificate via Marti (`/Marti/api/tls/signClient/v2`) and store credentials.
    Enroll {
        /// Marti base URL (e.g. `https://tak.example:8446/Marti`).
        #[arg(long)]
        url: String,
        /// Enrollment username (also used as the certificate CN).
        #[arg(long)]
        username: String,
        /// Enrollment password.
        #[arg(long, env = "OTAK_ENROLL_PASSWORD")]
        password: String,
        /// Client UID recorded against the issued certificate.
        #[arg(long, default_value = "otak-cli")]
        client_uid: String,
        /// Directory where `client.p12`, `truststore.p12`, and `ca.pem` are written.
        #[arg(long)]
        out_dir: PathBuf,
        /// Passphrase for generated PKCS#12 bundles.
        #[arg(long, default_value = "atakatak")]
        bundle_pass: String,
        /// Key algorithm (`p256` or `rsa2048`).
        #[arg(long, default_value = "p256")]
        key_algo: String,
        /// Request XML instead of JSON from `/api/tls/signClient/v2`.
        #[arg(long)]
        xml_response: bool,
    },
}

#[derive(Subcommand)]
enum DatapkgCommand {
    /// Build a TAK data package `.zip` with `MANIFEST/manifest.xml`.
    Build {
        /// Package UID stored in the manifest.
        #[arg(long)]
        uid: String,
        /// Human-readable package name.
        #[arg(long)]
        name: String,
        /// Output `.zip` file path.
        #[arg(short, long)]
        output: PathBuf,
        /// Files to include in the package (repeatable).
        #[arg(long = "file", required = true)]
        files: Vec<PathBuf>,
        /// Set `onReceiveDelete=true` in the manifest.
        #[arg(long)]
        on_receive_delete: bool,
    },
    /// Inspect an existing TAK data package `.zip`.
    Inspect {
        /// Path to the `.zip` data package.
        path: PathBuf,
    },
}

struct ClientTarget {
    to: Option<String>,
    server_name: Option<String>,
    ca: Option<PathBuf>,
    p12: Option<PathBuf>,
    p12_pass: Option<String>,
    format: OutputFormat,
}

impl ClientTarget {
    fn into_connection_config(
        self,
        cert: Option<PathBuf>,
        key: Option<PathBuf>,
        missing_msg: &str,
    ) -> Result<(ConnectionConfig, OutputFormat), String> {
        let to = self.to.ok_or_else(|| missing_msg.to_owned())?;
        let tls_cfg = tls(
            self.server_name,
            self.ca,
            cert,
            key,
            self.p12,
            self.p12_pass,
        )?;
        Ok((
            ConnectionConfig {
                address: to,
                tls: tls_cfg,
            },
            self.format,
        ))
    }
}

fn init_tracing(verbose: u8) {
    let default_level = match verbose {
        0 => "warn",
        1 => "info",
        2 => "debug",
        _ => "trace",
    };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_level));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_tracing(cli.verbose);

    let file_config = match cli.config.as_deref() {
        Some(path) => match FileConfig::load(path) {
            Ok(cfg) => cfg,
            Err(error) => {
                eprintln!("otak: {error}");
                return ExitCode::FAILURE;
            }
        },
        None => FileConfig::default(),
    };

    let target = ClientTarget {
        to: cli.to.or(file_config.to),
        server_name: cli.server_name.or(file_config.server_name),
        ca: cli.ca.or(file_config.ca),
        p12: cli.p12.or(file_config.p12),
        p12_pass: cli.p12_pass.or(file_config.p12_pass),
        format: cli.format.or(file_config.format).unwrap_or_default(),
    };
    let file_cert = file_config.cert;
    let file_key = file_config.key;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    match runtime.block_on(run(cli.command, target, file_cert, file_key)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("otak: {error}");
            ExitCode::FAILURE
        }
    }
}

#[expect(clippy::too_many_lines, reason = "subcommand dispatch")]
async fn run(
    command: Command,
    target: ClientTarget,
    file_cert: Option<PathBuf>,
    file_key: Option<PathBuf>,
) -> Result<(), String> {
    match command {
        Command::Version => {
            println!("otak {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::Send {
            xml,
            stdin,
            uid,
            cot_type,
            lat,
            lon,
            callsign,
            mesh,
            interface,
            v0,
            cert,
            key,
            wait,
        } => {
            let event = build_send_event(xml, stdin, uid, cot_type, lat, lon, callsign)?;
            if let Some(group_addr) = mesh {
                send_mesh(group_addr, interface, v0, &event).await
            } else {
                let (config, format) = target.into_connection_config(
                    cert.or(file_cert),
                    key.or(file_key),
                    "missing target address (pass --to, --mesh, or set `to` in config)",
                )?;
                send_stream(config, &event, wait, format).await
            }
        }
        Command::Chat {
            text,
            room,
            sender,
            sender_uid,
            cert,
            key,
            watch,
        } => {
            let (config, format) = target.into_connection_config(
                cert.or(file_cert),
                key.or(file_key),
                "missing target address (pass --to or set `to` in config)",
            )?;
            chat(config, text, room, sender, sender_uid, watch, format).await
        }
        Command::Listen {
            bind,
            mesh,
            interface,
            cert,
            key,
            client_ca,
            filter_type,
            filter_uid,
            count,
        } => {
            let filter = EventFilter {
                cot_type: filter_type,
                uid: filter_uid,
            };
            if let Some(group_addr) = mesh {
                listen_mesh(group_addr, interface, &filter, count, target.format).await
            } else if let Some(bind_addr) = bind {
                listen_bind(
                    bind_addr,
                    cert,
                    key,
                    client_ca,
                    &filter,
                    count,
                    target.format,
                )
                .await
            } else {
                let (config, format) = target.into_connection_config(
                    cert.or(file_cert),
                    key.or(file_key),
                    "specify --bind, --to, or --mesh for `otak listen`",
                )?;
                listen_connect(config, &filter, count, format).await
            }
        }
        Command::Mesh {
            join,
            interface,
            send,
            uid,
            callsign,
            lat,
            lon,
            interval_ms,
            count,
            v0,
        } => {
            mesh(
                join,
                interface,
                send,
                uid,
                callsign,
                lat,
                lon,
                interval_ms,
                count,
                v0,
                target.format,
            )
            .await
        }
        Command::Probe {
            host,
            ports,
            tls_ports,
            timeout_ms,
            cert,
            key,
        } => {
            let tls_cfg = tls(
                target.server_name,
                target.ca,
                cert.or(file_cert),
                key.or(file_key),
                target.p12,
                target.p12_pass,
            )?;
            probe(
                &host,
                &ports,
                &tls_ports,
                std::time::Duration::from_millis(timeout_ms),
                tls_cfg,
                target.format,
            )
            .await
        }
        Command::Datapkg { action } => datapkg(action, target.format),
        Command::Enroll {
            url,
            username,
            password,
            client_uid,
            out_dir,
            bundle_pass,
            key_algo,
            xml_response,
        } => {
            enroll(
                url,
                username,
                password,
                client_uid,
                out_dir,
                bundle_pass,
                key_algo,
                xml_response,
                target.format,
            )
            .await
        }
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
    p12_pass: Option<String>,
) -> Result<Option<TlsConfig>, String> {
    if p12.is_some() && (cert.is_some() || key.is_some()) {
        return Err("cannot combine PKCS#12 (--p12) with PEM (--cert/--key) identity".into());
    }
    if p12_pass.is_some() && p12.is_none() {
        return Err("--p12-pass requires --p12".into());
    }
    if cert.is_some() != key.is_some() {
        return Err("--cert and --key must be provided together".into());
    }
    if ca.is_none() && cert.is_none() && p12.is_none() {
        return Ok(None);
    }
    let identity = if let Some(path) = p12 {
        Some(Identity::Pkcs12 {
            path,
            passphrase: p12_pass.unwrap_or_default(),
        })
    } else if let (Some(cert_chain), Some(key)) = (cert, key) {
        Some(Identity::Pem { cert_chain, key })
    } else {
        None
    };
    Ok(Some(TlsConfig {
        server_name,
        ca,
        identity,
    }))
}

async fn chat(
    config: ConnectionConfig,
    text: String,
    room: String,
    sender: String,
    sender_uid: String,
    watch: u64,
    format: OutputFormat,
) -> Result<(), String> {
    debug!(address = %config.address, room = %room, "sending GeoChat");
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
                println!("{}", format_event(&event, format));
            }
        }
    }
    connection.close().await.map_err(|error| error.to_string())
}

fn event_from_stdin() -> Result<Event, String> {
    let mut xml = String::new();
    std::io::stdin()
        .read_to_string(&mut xml)
        .map_err(|error| format!("stdin: {error}"))?;
    Event::from_xml(&xml).map_err(|error| format!("stdin: {error}"))
}

fn build_send_event(
    xml: Option<PathBuf>,
    stdin: bool,
    uid: Option<String>,
    cot_type: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
    callsign: Option<String>,
) -> Result<Event, String> {
    if stdin {
        return event_from_stdin();
    }
    if let Some(path) = xml {
        if path.as_os_str() == "-" {
            return event_from_stdin();
        }
        return event_from_file(&path);
    }
    let time = CotTime::now().map_err(|error| error.to_string())?;
    let mut event = Event::builder(&uid.unwrap_or_default(), &cot_type.unwrap_or_default())
        .time(time)
        .point(Point {
            lat: lat.unwrap_or_default(),
            lon: lon.unwrap_or_default(),
            hae: UNKNOWN,
            ce: UNKNOWN,
            le: UNKNOWN,
        })
        .build()
        .map_err(|error| error.to_string())?;
    if let Some(callsign) = callsign {
        event.detail.elements.push(otak_cot::Element {
            name: "contact".into(),
            attrs: vec![("callsign".into(), callsign)],
            inner_xml: String::new(),
        });
    }
    Ok(event)
}

async fn send_mesh(
    group_addr: SocketAddrV4,
    interface: Ipv4Addr,
    v0: bool,
    event: &Event,
) -> Result<(), String> {
    let version = if v0 {
        ProtocolVersion::V0
    } else {
        ProtocolVersion::V1
    };
    let config = MeshConfig {
        group: *group_addr.ip(),
        port: group_addr.port(),
        interface,
        send_version: version,
        multicast_loop: true,
        ttl: 1,
    };
    debug!(target = %group_addr, uid = %event.uid, "sending CoT mesh datagram");
    let socket = MeshSocket::bind(&config).map_err(|error| error.to_string())?;
    socket.send(event).await.map_err(|error| error.to_string())
}

async fn send_stream(
    config: ConnectionConfig,
    event: &Event,
    wait: u64,
    format: OutputFormat,
) -> Result<(), String> {
    debug!(address = %config.address, uid = %event.uid, "sending CoT event");
    let mut connection = otak_net::connect(&config)
        .await
        .map_err(|error| error.to_string())?;
    connection
        .handshake(std::time::Duration::from_millis(800))
        .await
        .map_err(|error| error.to_string())?;
    connection
        .send(event)
        .await
        .map_err(|error| error.to_string())?;
    if wait == 0 {
        // TAK Server drops in-flight data on an immediate close; allow it to consume the frame.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    if wait > 0 {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(wait);
        while let Ok(Ok(payload)) = tokio::time::timeout_at(deadline, connection.next()).await {
            println!("{}", format_event(payload.event(), format));
        }
    }
    connection.close().await.map_err(|error| error.to_string())
}

struct EventFilter {
    cot_type: Option<String>,
    uid: Option<String>,
}

impl EventFilter {
    fn matches(&self, event: &Event) -> bool {
        if let Some(prefix) = self.cot_type.as_deref()
            && !event.cot_type.starts_with(prefix)
        {
            return false;
        }
        if let Some(uid) = self.uid.as_deref()
            && event.uid != uid
        {
            return false;
        }
        true
    }
}

async fn print_stream(
    connection: &mut otak_net::Connection,
    filter: &EventFilter,
    count: Option<u64>,
    format: OutputFormat,
) -> Result<(), String> {
    let mut printed = 0_u64;
    loop {
        if let Some(limit) = count
            && printed >= limit
        {
            return Ok(());
        }
        match tokio::time::timeout(std::time::Duration::from_secs(20), connection.next()).await {
            Err(_) => {
                connection.ping().await.map_err(|error| error.to_string())?;
            }
            Ok(Ok(payload)) => {
                let event = payload.event();
                if filter.matches(event) {
                    println!("{}", format_event(event, format));
                    printed += 1;
                }
            }
            Ok(Err(otak_net::NetError::Closed)) => return Ok(()),
            Ok(Err(error)) => return Err(error.to_string()),
        }
    }
}

async fn listen_bind(
    bind: SocketAddr,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    client_ca: Option<PathBuf>,
    filter: &EventFilter,
    count: Option<u64>,
    format: OutputFormat,
) -> Result<(), String> {
    debug!(bind = %bind, "listening for TAK stream");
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
    print_stream(&mut connection, filter, count, format).await
}

async fn listen_connect(
    config: ConnectionConfig,
    filter: &EventFilter,
    count: Option<u64>,
    format: OutputFormat,
) -> Result<(), String> {
    debug!(address = %config.address, "connecting to TAK stream for listening");
    let mut connection = otak_net::connect(&config)
        .await
        .map_err(|error| error.to_string())?;
    print_stream(&mut connection, filter, count, format).await?;
    connection.close().await.map_err(|error| error.to_string())
}

async fn listen_mesh(
    group_addr: SocketAddrV4,
    interface: Ipv4Addr,
    filter: &EventFilter,
    count: Option<u64>,
    format: OutputFormat,
) -> Result<(), String> {
    debug!(group = %group_addr, "listening on UDP multicast mesh");
    let socket = MeshSocket::bind(&MeshConfig {
        group: *group_addr.ip(),
        port: group_addr.port(),
        interface,
        ..MeshConfig::default()
    })
    .map_err(|error| error.to_string())?;
    let mut printed = 0_u64;
    loop {
        if let Some(limit) = count
            && printed >= limit
        {
            return Ok(());
        }
        match socket.recv().await {
            Ok((payload, _)) => {
                let event = payload.event();
                if filter.matches(event) {
                    println!("{}", format_event(event, format));
                    printed += 1;
                }
            }
            Err(error) => eprintln!("otak: dropped datagram: {error}"),
        }
    }
}

fn build_self_sa(uid: &str, callsign: &str, lat: f64, lon: f64) -> Result<Event, String> {
    let now = CotTime::now().map_err(|error| error.to_string())?;
    let mut event = Event::builder(uid, "a-f-G-U-C")
        .how("m-g")
        .time(now)
        .point(Point {
            lat,
            lon,
            hae: UNKNOWN,
            ce: UNKNOWN,
            le: UNKNOWN,
        })
        .build()
        .map_err(|error| error.to_string())?;
    event.detail.elements.push(otak_cot::Element {
        name: "contact".into(),
        attrs: vec![("callsign".into(), callsign.to_owned())],
        inner_xml: String::new(),
    });
    Ok(event)
}

#[expect(clippy::too_many_arguments, reason = "mesh command options")]
async fn mesh(
    join: SocketAddrV4,
    interface: Ipv4Addr,
    send: Option<PathBuf>,
    uid: Option<String>,
    callsign: String,
    lat: f64,
    lon: f64,
    interval_ms: u64,
    count: Option<u64>,
    v0: bool,
    format: OutputFormat,
) -> Result<(), String> {
    let version = if v0 {
        ProtocolVersion::V0
    } else {
        ProtocolVersion::V1
    };
    let socket = MeshSocket::bind(&MeshConfig {
        group: *join.ip(),
        port: join.port(),
        interface,
        send_version: version,
        multicast_loop: true,
        ttl: 1,
    })
    .map_err(|error| error.to_string())?;
    debug!(join = %join, interface = %interface, "joined mesh");

    if let Some(path) = send {
        let event = event_from_file(&path)?;
        socket
            .send(&event)
            .await
            .map_err(|error| error.to_string())?;
    }

    let mut ticker = uid
        .as_ref()
        .map(|_| tokio::time::interval(std::time::Duration::from_millis(interval_ms.max(10))));
    let mut seen = 0_u64;
    loop {
        if let Some(limit) = count
            && seen >= limit
        {
            return Ok(());
        }
        tokio::select! {
            () = async {
                match ticker.as_mut() {
                    Some(interval) => {
                        interval.tick().await;
                    }
                    None => std::future::pending::<()>().await,
                }
            }, if ticker.is_some() => {
                if let Some(self_uid) = uid.as_deref() {
                    let sa = build_self_sa(self_uid, &callsign, lat, lon)?;
                    socket.send(&sa).await.map_err(|error| error.to_string())?;
                }
            }
            received = socket.recv() => {
                match received {
                    Ok((payload, _)) => {
                        let event = payload.event();
                        if uid.as_deref() == Some(event.uid.as_str()) {
                            continue;
                        }
                        println!("{}", format_event(event, format));
                        seen += 1;
                    }
                    Err(error) => eprintln!("otak: dropped datagram: {error}"),
                }
            }
        }
    }
}

#[derive(serde::Serialize)]
struct ProbePortReport {
    port: u16,
    open: bool,
    tls: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    protocol: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offered_versions: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_uid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

async fn probe_one(
    host: &str,
    port: u16,
    is_tls: bool,
    timeout: std::time::Duration,
    tls_cfg: Option<TlsConfig>,
) -> ProbePortReport {
    let address = format!("{host}:{port}");
    let tcp_ok = tokio::time::timeout(timeout, tokio::net::TcpStream::connect(&address))
        .await
        .ok()
        .and_then(Result::ok)
        .is_some();
    if !tcp_ok {
        return ProbePortReport {
            port,
            open: false,
            tls: is_tls,
            protocol: None,
            offered_versions: None,
            server_uid: None,
            server_version: None,
            note: None,
        };
    }

    let conn_cfg = ConnectionConfig {
        address,
        tls: if is_tls {
            Some(tls_cfg.unwrap_or_default())
        } else {
            None
        },
    };
    let connected = tokio::time::timeout(timeout, otak_net::connect(&conn_cfg)).await;
    let Ok(Ok(mut conn)) = connected else {
        let note = match connected {
            Err(_) => "handshake timed out".to_owned(),
            Ok(Err(err)) => err.to_string(),
            Ok(Ok(_)) => unreachable!(),
        };
        return ProbePortReport {
            port,
            open: true,
            tls: is_tls,
            protocol: None,
            offered_versions: None,
            server_uid: None,
            server_version: None,
            note: Some(note),
        };
    };

    let version = conn
        .handshake(timeout)
        .await
        .unwrap_or_else(|_| conn.version());
    let protocol = match version {
        ProtocolVersion::V0 => "v0",
        ProtocolVersion::V1 => "v1",
    };
    let offered_versions = conn.offered_versions().map(<[u32]>::to_vec);
    let server_uid = conn.server_uid().map(str::to_owned);
    let server_version = conn.server_version().map(str::to_owned);
    let _ = conn.close().await;

    ProbePortReport {
        port,
        open: true,
        tls: is_tls,
        protocol: Some(protocol),
        offered_versions,
        server_uid,
        server_version,
        note: None,
    }
}

async fn probe(
    host: &str,
    ports: &[u16],
    tls_ports: &[u16],
    timeout: std::time::Duration,
    tls_cfg: Option<TlsConfig>,
    format: OutputFormat,
) -> Result<(), String> {
    let mut reports = Vec::with_capacity(ports.len());
    for &port in ports {
        let is_tls = tls_ports.contains(&port);
        reports.push(probe_one(host, port, is_tls, timeout, tls_cfg.clone()).await);
    }

    if format == OutputFormat::Json {
        let payload = serde_json::json!({
            "host": host,
            "ports": reports,
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
        println!("{text}");
    } else {
        for report in &reports {
            let transport = if report.tls { "tls" } else { "tcp" };
            if !report.open {
                println!("{}/{transport} closed", report.port);
                continue;
            }
            let mut fields = vec![format!("{}/{transport} open", report.port)];
            if let Some(proto) = report.protocol {
                fields.push(format!("protocol={proto}"));
            }
            if let Some(uid) = &report.server_uid {
                fields.push(format!("server_uid={uid}"));
            }
            if let Some(ver) = &report.server_version {
                fields.push(format!("server_version={ver}"));
            }
            if let Some(note) = &report.note {
                fields.push(format!("note=\"{note}\""));
            }
            println!("{}", fields.join(" "));
        }
    }
    Ok(())
}

fn datapkg(action: DatapkgCommand, format: OutputFormat) -> Result<(), String> {
    match action {
        DatapkgCommand::Build {
            uid,
            name,
            output,
            files,
            on_receive_delete,
        } => {
            let mut contents = Vec::with_capacity(files.len());
            let mut entries = Vec::with_capacity(files.len());
            for path in files {
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| format!("invalid file name: {}", path.display()))?
                    .to_owned();
                let data =
                    std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                contents.push(otak_datapkg::ContentEntry {
                    zip_entry: file_name.clone(),
                    ignore: false,
                });
                entries.push((file_name, data));
            }
            let pkg = otak_datapkg::DataPackage {
                manifest: otak_datapkg::Manifest {
                    uid,
                    name,
                    on_receive_delete,
                    contents,
                },
                files: entries,
            };
            let bytes = pkg.write_zip().map_err(|error| error.to_string())?;
            std::fs::write(&output, bytes)
                .map_err(|error| format!("{}: {error}", output.display()))?;
            println!("{}", output.display());
            Ok(())
        }
        DatapkgCommand::Inspect { path } => {
            let bytes =
                std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let pkg =
                otak_datapkg::DataPackage::read_zip(&bytes).map_err(|error| error.to_string())?;
            if format == OutputFormat::Json {
                let files: Vec<serde_json::Value> = pkg
                    .files
                    .iter()
                    .map(|(name, data)| serde_json::json!({ "path": name, "bytes": data.len() }))
                    .collect();
                let payload = serde_json::json!({
                    "uid": pkg.manifest.uid,
                    "name": pkg.manifest.name,
                    "on_receive_delete": pkg.manifest.on_receive_delete,
                    "files": files,
                });
                let text =
                    serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
                println!("{text}");
            } else {
                println!(
                    "uid={} name=\"{}\" on_receive_delete={}",
                    pkg.manifest.uid, pkg.manifest.name, pkg.manifest.on_receive_delete
                );
                for (name, data) in &pkg.files {
                    println!("  {name} ({} bytes)", data.len());
                }
            }
            Ok(())
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "enroll command flow"
)]
async fn enroll(
    url: String,
    username: String,
    password: String,
    client_uid: String,
    out_dir: PathBuf,
    bundle_pass: String,
    key_algo: String,
    xml_response: bool,
    format: OutputFormat,
) -> Result<(), String> {
    use base64::Engine as _;

    let algo = match key_algo.as_str() {
        "p256" => otak_pki::KeyAlgorithm::P256,
        "rsa2048" => otak_pki::KeyAlgorithm::Rsa2048,
        other => {
            return Err(format!(
                "unsupported --key-algo `{other}` (expected p256 or rsa2048)"
            ));
        }
    };
    let client = otak_marti::MartiClient::new(
        url,
        otak_marti::Auth::Basic {
            username: username.clone(),
            password,
        },
    );
    let cert_cfg = client
        .tls_config()
        .await
        .map_err(|error| error.to_string())?;
    let org = cert_cfg
        .name_entries
        .iter()
        .find(|entry| entry.name == "O")
        .map(|entry| entry.value.as_str());

    let key_pair = otak_pki::ClientKeyPair::generate(algo).map_err(|error| error.to_string())?;
    let csr = key_pair
        .create_csr(&username, org)
        .map_err(|error| error.to_string())?;

    let resp_format = if xml_response {
        otak_marti::EnrollmentFormat::Xml
    } else {
        otak_marti::EnrollmentFormat::Json
    };
    let signed = client
        .sign_client_v2(
            csr.pem(),
            &client_uid,
            Some(env!("CARGO_PKG_VERSION")),
            resp_format,
        )
        .await
        .map_err(|error| error.to_string())?;

    std::fs::create_dir_all(&out_dir).map_err(|error| format!("{}: {error}", out_dir.display()))?;

    let p12_path = out_dir.join("client.p12");
    let p12_bytes = otak_pki::write_identity_pkcs12(
        &username,
        key_pair.private_key_der(),
        signed.full_chain_der(),
        &bundle_pass,
    )
    .map_err(|error| error.to_string())?;
    std::fs::write(&p12_path, p12_bytes)
        .map_err(|error| format!("{}: {error}", p12_path.display()))?;

    let mut truststore_path = None;
    let mut ca_pem_path = None;
    if !signed.ca_chain_der.is_empty() {
        let ts_path = out_dir.join("truststore.p12");
        let ts_bytes = otak_pki::write_truststore_pkcs12(&signed.ca_chain_der, &bundle_pass)
            .map_err(|error| error.to_string())?;
        std::fs::write(&ts_path, ts_bytes)
            .map_err(|error| format!("{}: {error}", ts_path.display()))?;
        truststore_path = Some(ts_path);

        let pem_path = out_dir.join("ca.pem");
        let mut pem = String::new();
        for der in &signed.ca_chain_der {
            let b64 = base64::engine::general_purpose::STANDARD.encode(der);
            pem.push_str("-----BEGIN CERTIFICATE-----\n");
            for chunk in b64.as_bytes().chunks(64) {
                if let Ok(line) = std::str::from_utf8(chunk) {
                    pem.push_str(line);
                    pem.push('\n');
                }
            }
            pem.push_str("-----END CERTIFICATE-----\n");
        }
        std::fs::write(&pem_path, pem)
            .map_err(|error| format!("{}: {error}", pem_path.display()))?;
        ca_pem_path = Some(pem_path);
    }

    if format == OutputFormat::Json {
        let payload = serde_json::json!({
            "client_p12": p12_path,
            "truststore_p12": truststore_path,
            "ca_pem": ca_pem_path,
            "validity_days": cert_cfg.validity_days,
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
        println!("{text}");
    } else {
        println!("enrolled identity: {}", p12_path.display());
        if let Some(ts) = &truststore_path {
            println!("truststore: {}", ts.display());
        }
        if let Some(ca) = &ca_pem_path {
            println!("ca pem: {}", ca.display());
        }
    }
    Ok(())
}
