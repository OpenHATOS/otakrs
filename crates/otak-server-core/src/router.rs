use otak_cot::Event;
use otak_net::{Connection, NetError, ServerTls, accept, accept_plain};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

/// Policy applied when a connected client's outbound queue reaches capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SlowClientPolicy {
    /// Drop the newly routed event for that slow client while keeping the connection open.
    #[default]
    DropNewest,
    /// Evict the slow client from the router, closing its outbound channel.
    Disconnect,
}

/// Configuration for [`CotRouter`].
#[derive(Debug, Clone)]
pub struct RouterConfig {
    /// Maximum number of queued outbound events per connected client.
    pub max_client_queue: usize,
    /// Action taken when a client's outbound queue is full.
    pub slow_client_policy: SlowClientPolicy,
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            max_client_queue: 64,
            slow_client_policy: SlowClientPolicy::DropNewest,
        }
    }
}

/// Summary of one fan-out routing pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RouteReport {
    pub delivered: usize,
    pub dropped: usize,
    pub disconnected: usize,
}

#[derive(Debug)]
struct ClientSlot {
    groups: HashSet<String>,
    tx: mpsc::Sender<Event>,
}

/// Group-aware `CoT` fan-out router with bounded per-client backpressure.
#[derive(Clone, Debug)]
pub struct CotRouter {
    config: RouterConfig,
    next_id: Arc<AtomicU64>,
    clients: Arc<RwLock<HashMap<u64, ClientSlot>>>,
}

impl CotRouter {
    /// Create a new `CoT` router with the given backpressure configuration.
    #[must_use]
    pub fn new(config: RouterConfig) -> Self {
        Self {
            config,
            next_id: Arc::new(AtomicU64::new(1)),
            clients: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Number of currently registered streaming clients.
    #[must_use]
    pub fn client_count(&self) -> usize {
        self.clients.read().map_or(0, |map| map.len())
    }

    /// Register a client belonging to `groups` and return its assigned ID and outbound receiver.
    #[must_use]
    pub fn register(
        &self,
        groups: impl IntoIterator<Item = String>,
    ) -> (u64, mpsc::Receiver<Event>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let cap = self.config.max_client_queue.max(1);
        let (tx, rx) = mpsc::channel(cap);
        let groups: HashSet<String> = groups.into_iter().collect();
        if let Ok(mut map) = self.clients.write() {
            map.insert(id, ClientSlot { groups, tx });
        }
        (id, rx)
    }

    /// Remove a client from the router.
    pub fn unregister(&self, id: u64) {
        if let Ok(mut map) = self.clients.write() {
            map.remove(&id);
        }
    }

    /// Fan out `event` from `sender_id` to every other client sharing at least one group.
    #[must_use]
    pub fn route_from(&self, sender_id: u64, event: &Event) -> RouteReport {
        let mut report = RouteReport::default();
        let mut to_evict = Vec::new();

        {
            let Ok(map) = self.clients.read() else {
                return report;
            };
            let Some(sender) = map.get(&sender_id) else {
                return report;
            };
            for (&peer_id, peer) in map.iter() {
                if peer_id == sender_id {
                    continue;
                }
                if sender.groups.is_disjoint(&peer.groups) {
                    continue;
                }
                match peer.tx.try_send(event.clone()) {
                    Ok(()) => report.delivered += 1,
                    Err(TrySendError::Full(_)) => match self.config.slow_client_policy {
                        SlowClientPolicy::DropNewest => report.dropped += 1,
                        SlowClientPolicy::Disconnect => {
                            report.disconnected += 1;
                            to_evict.push(peer_id);
                        }
                    },
                    Err(TrySendError::Closed(_)) => {
                        report.disconnected += 1;
                        to_evict.push(peer_id);
                    }
                }
            }
        }

        if !to_evict.is_empty()
            && let Ok(mut map) = self.clients.write()
        {
            for peer_id in to_evict {
                map.remove(&peer_id);
            }
        }
        report
    }

    /// Drive one negotiated [`Connection`] until EOF, error, or eviction.
    ///
    /// Protocol negotiation (`ServerNegotiator`) and keepalive ping/pong (`t-x-c-t` / `t-x-c-t-r`)
    /// are handled transparently by [`Connection::next`].
    ///
    /// # Errors
    /// Returns [`NetError`] on transport or framing errors.
    pub async fn serve_connection(
        &self,
        mut conn: Connection,
        groups: Vec<String>,
    ) -> Result<(), NetError> {
        let (id, mut rx) = self.register(groups);
        let result = loop {
            tokio::select! {
                incoming = conn.next() => {
                    match incoming {
                        Ok(payload) => {
                            let _ = self.route_from(id, payload.event());
                        }
                        Err(NetError::Closed) => break Ok(()),
                        Err(err) => break Err(err),
                    }
                }
                outbound = rx.recv() => {
                    match outbound {
                        Some(event) => {
                            if let Err(err) = conn.send(&event).await {
                                break Err(err);
                            }
                        }
                        None => break Ok(()),
                    }
                }
            }
        };
        self.unregister(id);
        result
    }

    /// Accept mTLS connections on `listener` (port 8089) and spawn a router task per client.
    ///
    /// # Errors
    /// Returns [`NetError`] if accepting a connection fails fatally.
    pub async fn serve_mtls(
        self,
        listener: TcpListener,
        tls: ServerTls,
        default_groups: Vec<String>,
    ) -> Result<(), NetError> {
        loop {
            let conn = accept(&listener, &tls).await?;
            let router = self.clone();
            let groups = default_groups.clone();
            tokio::spawn(async move {
                let _ = router.serve_connection(conn, groups).await;
            });
        }
    }

    /// Accept plain TCP connections on `listener` (optional `--insecure-tcp` on port 8087)
    /// and spawn a router task per client.
    ///
    /// # Errors
    /// Returns [`NetError`] if accepting a connection fails fatally.
    pub async fn serve_insecure_tcp(
        self,
        listener: TcpListener,
        default_groups: Vec<String>,
    ) -> Result<(), NetError> {
        loop {
            let conn = accept_plain(&listener).await?;
            let router = self.clone();
            let groups = default_groups.clone();
            tokio::spawn(async move {
                let _ = router.serve_connection(conn, groups).await;
            });
        }
    }
}
