mod alerts;
mod basemaps;
mod chat;
#[allow(dead_code)]
mod connections;
mod coords;
mod editor;
mod gis;
#[allow(dead_code)]
mod inspector;
mod live;
mod map;
mod measure;
mod missions;
mod network;
#[allow(dead_code)]
mod shapes;
#[allow(dead_code)]
mod tactical;

use chat::ChatLog;
use connections::ConnectionManager;
use editor::Editor;
use iced::{
    Alignment, Element, Fill, Point, Size, Subscription, Task, Theme, Vector, color,
    widget::{
        Space, button, canvas, column, container, horizontal_space, row, stack, text, text_input,
    },
    window,
};
use inspector::ObjectStore;
use live::LiveFeed;
use map::{Tile, Viewport};
use network::{Network, TileImage};
use otak_cot::{Feature, Kind, Vertex};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

const INITIAL: Size = Size::new(960., 640.);
const HEADER: f32 = 56.;
const FOOTER: f32 = 46.;

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let network = Network::new()?;
    iced::application("otakrs • Shared map", App::update, App::view)
        .window(window::Settings {
            size: INITIAL,
            min_size: Some(Size::new(740., 400.)),
            ..window::Settings::default()
        })
        .theme(|_| Theme::Dark)
        .subscription(|_| {
            Subscription::batch([
                iced::time::every(Duration::from_millis(800)).map(|_| Message::Sync),
                iced::Subscription::run(live::feed),
                window::resize_events().map(|(_, size)| Message::Resize(size)),
            ])
        })
        .run_with(move || App::new(network))?;
    Ok(())
}

#[derive(Debug, Clone)]
enum Message {
    Sync,
    Received(Result<Vec<(i64, Feature)>, String>),
    Tool(Kind),
    Click(Vertex),
    Undo,
    Cancel,
    Finish,
    Sent(Kind, Result<(), String>),
    Select(usize),
    Pan(Vector),
    Zoom(i8, Option<Point>),
    Resize(Size),
    Loaded(Tile, Option<TileImage>),
    RetryTiles,
    Live(Box<otak_cot::Event>),
    SelectLive(Option<String>),
    ChatInput(String),
    SendChat,
    ChatSent(Result<(), String>),
    ToggleChat,
    ToggleContacts,
    ToggleConnections,
    SelectProfile(usize),
    SetProfileAddress(String),
    ToggleProfileTls,
    ToggleChannel(String),
    ToggleInspector,
    InspectName(String),
    InspectRemarks(String),
    InspectLat(String),
    InspectLon(String),
    ApplyInspectMove,
    DeleteSelected,
    DropRangeRing,
    CycleStyle,
    CursorMoved(Option<Vertex>),
    CycleCoordFormat,
    ToggleGrid,
    GotoInput(String),
    SubmitGoto,
    CycleBasemap,
    CycleBasemapOpacity,
    ToggleOverlays,
    OverlayPathInput(String),
    ImportOverlayFile,
    ToggleLayer(usize),
    RemoveLayer(usize),
    ExportGeoJson,
    ExportKml,
    ToggleTrails,
    ToggleSelfSa,
    SelfCallsign(String),
    SelfTeam(String),
    SelfLat(String),
    SelfLon(String),
    BroadcastSelfSa,
    ContactFilter(String),
    TogglePackages,
    PkgPathInput(String),
    ImportDataPkg,
    ExportDataPkg,
    MissionNameInput(String),
    AddMission,
    ToggleMission(usize),
    ToggleMeasure,
    ClearMeasure,
    ToggleAlerts,
    TriggerEmergency(alerts::EmergencyKind),
    CancelEmergency,
    AckAlert(String),
    FocusAlert(Vertex),
    ClearResolvedAlerts,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent UI display toggles"
)]
struct App {
    network: Arc<Network>,
    map: Viewport,
    tiles: HashMap<Tile, TileImage>,
    loading: HashSet<Tile>,
    failed: HashSet<Tile>,
    features: Vec<Feature>,
    editor: Editor,
    selected: usize,
    cursor: i64,
    reading: bool,
    pending: usize,
    status: &'static str,
    send_failed: bool,
    live: LiveFeed,
    chat: ChatLog,
    conversation: Option<String>,
    drafts: HashMap<String, String>,
    chat_error: Option<String>,
    overlay: Overlay,
    connections: ConnectionManager,
    objects: ObjectStore,
    inspect_lat: String,
    inspect_lon: String,
    style_index: usize,
    coord_format: coords::CoordFormat,
    cursor_pos: Option<Vertex>,
    show_grid: bool,
    goto_input: String,
    basemaps: basemaps::BasemapManager,
    overlays: gis::OverlayStore,
    overlay_path: String,
    overlay_status: Option<String>,
    show_trails: bool,
    self_callsign: String,
    self_team: String,
    self_lat: String,
    self_lon: String,
    contact_filter: String,
    missions: missions::MissionManager,
    pkg_path: String,
    mission_input: String,
    pkg_status: Option<String>,
    measure: measure::MeasureState,
    geofences: measure::GeofenceMonitor,
    fence_notice: Option<String>,
    alerts: alerts::AlertInbox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    Chat,
    Contacts,
    Connections,
    Inspector,
    Overlays,
    SelfSa,
    Packages,
    Alerts,
}

fn draft_key(conversation: Option<&str>) -> String {
    conversation.unwrap_or_default().to_owned()
}

fn chat_target(conversation: Option<&str>, live: &LiveFeed) -> String {
    conversation
        .filter(|uid| live.units.contains_key(*uid))
        .unwrap_or("All")
        .to_owned()
}

fn contact_label(callsign: &str, uid: &str, duplicate: bool, unread: usize) -> String {
    let suffix: String = uid
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let mut label = if duplicate {
        format!("{callsign} · {suffix}")
    } else {
        callsign.to_owned()
    };
    if unread > 0 {
        label = format!("{label} ({unread})");
    }
    label
}

fn map_size(window: Size) -> Size {
    Size::new(window.width, (window.height - HEADER - FOOTER).max(0.))
}

impl App {
    fn new(network: Network) -> (Self, Task<Message>) {
        let mut app = Self {
            network: Arc::new(network),
            map: Viewport::new(map_size(INITIAL)),
            tiles: HashMap::new(),
            loading: HashSet::new(),
            failed: HashSet::new(),
            features: Vec::new(),
            editor: Editor::new(Kind::Pin),
            selected: 0,
            cursor: 0,
            reading: false,
            pending: 0,
            status: "Connecting",
            send_failed: false,
            live: LiveFeed::default(),
            chat: ChatLog::default(),
            conversation: None,
            drafts: HashMap::new(),
            chat_error: None,
            overlay: Overlay::None,
            connections: ConnectionManager::default(),
            objects: ObjectStore::default(),
            inspect_lat: String::new(),
            inspect_lon: String::new(),
            style_index: 0,
            coord_format: coords::CoordFormat::Dd,
            cursor_pos: None,
            show_grid: false,
            goto_input: String::new(),
            basemaps: basemaps::BasemapManager::default(),
            overlays: gis::OverlayStore::default(),
            overlay_path: String::new(),
            overlay_status: None,
            show_trails: true,
            self_callsign: "OTAK-MAP".to_owned(),
            self_team: "Cyan".to_owned(),
            self_lat: "38.8977".to_owned(),
            self_lon: "-77.0365".to_owned(),
            contact_filter: String::new(),
            missions: missions::MissionManager::default(),
            pkg_path: String::new(),
            mission_input: String::new(),
            pkg_status: None,
            measure: measure::MeasureState::default(),
            geofences: measure::GeofenceMonitor::default(),
            fence_notice: None,
            alerts: alerts::AlertInbox::default(),
        };
        let start = Task::batch([app.sync(), app.load_tiles()]);
        (app, start)
    }

    fn sync(&mut self) -> Task<Message> {
        if self.reading {
            return Task::none();
        }
        self.reading = true;
        let network = self.network.clone();
        let cursor = self.cursor;
        Task::perform(
            async move { network.read(cursor).await.map_err(|e| e.to_string()) },
            Message::Received,
        )
    }

    fn load_tiles(&mut self) -> Task<Message> {
        let mut jobs = Vec::new();
        // Display all disk hits before refreshing expired tiles.
        for refresh in [false, true] {
            for (key, _) in self.map.tiles() {
                if self.loading.len() >= 4 {
                    break;
                }
                let tile = self.tiles.get(&key);
                if tile.is_some() != refresh
                    || tile.is_some_and(|image| !image.stale || self.network.cache_only)
                    || self.failed.contains(&key)
                    || !self.loading.insert(key)
                {
                    continue;
                }
                let network = self.network.clone();
                let source = self.basemaps.active().clone();
                jobs.push(Task::perform(
                    async move { network.tile(&source, key, refresh).await },
                    move |result| {
                        if let Err(e) = &result {
                            eprintln!("Tile {key:?}: {e}");
                        }
                        Message::Loaded(key, result.ok())
                    },
                ));
            }
        }
        Task::batch(jobs)
    }

    fn publish(&mut self, feature: Option<Feature>) -> Task<Message> {
        let Some(feature) = feature else {
            return Task::none();
        };
        let network = self.network.clone();
        let kind = feature.kind();
        self.pending += 1;
        self.send_failed = false;
        Task::perform(
            async move {
                network
                    .publish(feature.to_xml(jiff::Timestamp::now()))
                    .await
                    .map_err(|e| e.to_string())
            },
            move |result| Message::Sent(kind, result),
        )
    }

    #[expect(clippy::too_many_lines, reason = "one dispatch for all UI messages")]
    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Sync => {
                self.live.prune(jiff::Timestamp::now().as_millisecond());
                if let Some(uid) = &self.conversation
                    && !self.live.units.contains_key(uid)
                    && !self.connections.known_channels.iter().any(|c| c == uid)
                {
                    self.conversation = None;
                }
                return self.sync();
            }
            Message::Live(event) => {
                let group = event.detail.get("__group").and_then(|g| {
                    g.attrs
                        .iter()
                        .find(|(k, _)| k == "name")
                        .map(|(_, v)| v.as_str())
                });
                if self.connections.accepts_group(group) {
                    if self.live.apply(&event) {
                        for ev in self.geofences.evaluate(
                            &event.uid,
                            Vertex {
                                lat: event.point.lat,
                                lon: event.point.lon,
                            },
                        ) {
                            self.fence_notice = Some(match ev {
                                measure::GeofenceEvent::Entered { fence, uid } => {
                                    format!("Geofence ENTER: {uid} -> {fence}")
                                }
                                measure::GeofenceEvent::Exited { fence, uid } => {
                                    format!("Geofence EXIT: {uid} <- {fence}")
                                }
                            });
                        }
                    }
                    if self.chat.receive_in_rooms(
                        &event,
                        "otak-map-gui",
                        &self.connections.known_channels,
                    ) {
                        self.chat_error = None;
                    }
                    self.alerts.ingest(&event);
                }
                return Task::none();
            }
            Message::SelectLive(uid) => {
                self.overlay = if uid.is_some() {
                    Overlay::Chat
                } else {
                    Overlay::None
                };
                if let Some(uid) = &uid {
                    self.chat.clear_unread_for(uid);
                }
                self.conversation = uid;
                return Task::none();
            }
            Message::ToggleContacts => {
                self.overlay = if self.overlay == Overlay::Contacts {
                    Overlay::None
                } else {
                    Overlay::Contacts
                };
                return Task::none();
            }
            Message::ToggleConnections => {
                self.overlay = if self.overlay == Overlay::Connections {
                    Overlay::None
                } else {
                    Overlay::Connections
                };
                return Task::none();
            }
            Message::SelectProfile(idx) => {
                self.connections.select_profile(idx);
                return Task::none();
            }
            Message::SetProfileAddress(addr) => {
                self.connections.active_mut().address = addr;
                return Task::none();
            }
            Message::ToggleProfileTls => {
                let active = self.connections.active_mut();
                active.use_tls = !active.use_tls;
                return Task::none();
            }
            Message::ToggleChannel(ch) => {
                self.connections.toggle_channel(&ch);
                return Task::none();
            }
            Message::ToggleInspector => {
                if self.overlay == Overlay::Inspector {
                    self.overlay = Overlay::None;
                } else if let Some(feat) = self.features.get(self.selected) {
                    let anchor = feat.anchor();
                    self.inspect_lat = format!("{:.6}", anchor.lat);
                    self.inspect_lon = format!("{:.6}", anchor.lon);
                    self.overlay = Overlay::Inspector;
                }
                return Task::none();
            }
            Message::InspectName(val) => {
                if let Some(feat) = self.features.get(self.selected) {
                    let uid = inspector::feature_uid(feat);
                    self.objects.entry_mut(uid).name = val;
                }
                return Task::none();
            }
            Message::InspectRemarks(val) => {
                if let Some(feat) = self.features.get(self.selected) {
                    let uid = inspector::feature_uid(feat);
                    self.objects.entry_mut(uid).remarks = val;
                }
                return Task::none();
            }
            Message::InspectLat(val) => {
                self.inspect_lat = val;
                return Task::none();
            }
            Message::InspectLon(val) => {
                self.inspect_lon = val;
                return Task::none();
            }
            Message::ApplyInspectMove => {
                if let (Ok(lat), Ok(lon)) = (
                    self.inspect_lat.trim().parse::<f64>(),
                    self.inspect_lon.trim().parse::<f64>(),
                ) && let Some(feat) = self.features.get_mut(self.selected)
                    && inspector::move_feature(feat, Vertex { lat, lon })
                {
                    let uid = inspector::feature_uid(feat);
                    let meta = self.objects.entry_mut(uid).clone();
                    let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
                    let ev = inspector::update_event(feat, &meta, now);
                    self.map.center(feat.anchor());
                    return Task::perform(live::send_event(ev), Message::ChatSent);
                }
                return Task::none();
            }
            Message::DeleteSelected => {
                if self.selected < self.features.len() {
                    let removed = self.features.remove(self.selected);
                    let uid = inspector::feature_uid(&removed);
                    self.objects.mark_deleted(uid);
                    self.selected = self.selected.min(self.features.len().saturating_sub(1));
                    self.overlay = Overlay::None;
                    let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
                    let ev = inspector::delete_event(uid, now);
                    return Task::perform(live::send_event(ev), Message::ChatSent);
                }
                return Task::none();
            }
            Message::DropRangeRing => {
                if let Some(center) = self.features.get(self.selected).map(|f| {
                    let a = f.anchor();
                    Vertex {
                        lat: a.lat,
                        lon: a.lon,
                    }
                }) {
                    let verts = shapes::circle_polygon(center, 500.0, 24);
                    if let Some(drawing) =
                        otak_cot::Drawing::new(uuid::Uuid::new_v4(), Kind::Polygon, verts)
                    {
                        return self.publish(Some(Feature::Drawing(drawing)));
                    }
                }
                return Task::none();
            }
            Message::CycleStyle => {
                self.style_index = (self.style_index + 1) % shapes::DrawStyle::PALETTE.len();
                return Task::none();
            }
            Message::ToggleChat => {
                self.overlay = if self.overlay == Overlay::Chat {
                    Overlay::None
                } else {
                    Overlay::Chat
                };
                if self.overlay == Overlay::Chat {
                    self.chat.clear_unread();
                }
                return Task::none();
            }
            Message::ChatInput(value) => {
                self.drafts
                    .insert(draft_key(self.conversation.as_deref()), value);
                if let Some(uid) = &self.conversation {
                    self.chat.clear_unread_for(uid);
                }
                return Task::none();
            }
            Message::SendChat => return self.send_chat(),
            Message::ChatSent(result) => {
                if let Err(error) = result {
                    eprintln!("Chat send: {error}");
                    self.chat_error = Some("Chat send failed".into());
                } else {
                    self.chat_error = None;
                }
                return Task::none();
            }
            Message::Received(result) => {
                self.reading = false;
                match result {
                    Ok(records) => {
                        self.status = "Connected";
                        let more = records.len() == otak_pins::PAGE_SIZE;
                        for (id, feature) in records {
                            if !self.objects.is_deleted(inspector::feature_uid(&feature)) {
                                self.selected = self.features.len();
                                self.features.push(feature);
                            }
                            self.cursor = id;
                        }
                        if more {
                            return self.sync();
                        }
                    }
                    Err(e) => {
                        if self.status != "Offline · retrying" {
                            eprintln!("Map sync: {e}");
                        }
                        self.status = "Offline · retrying";
                    }
                }
                return Task::none();
            }
            Message::Tool(kind) => {
                if self.editor.points.is_empty() {
                    self.editor.kind = kind;
                }
                return Task::none();
            }
            Message::Click(v) => {
                if self.measure.active {
                    self.measure.points.push(v);
                    return Task::none();
                }
                let feature = self.editor.click(v);
                return self.publish(feature);
            }
            Message::Undo => {
                self.editor.points.pop();
                return Task::none();
            }
            Message::Cancel => {
                self.editor = Editor::new(Kind::Pin);
                self.send_failed = false;
                return Task::none();
            }
            Message::Finish => {
                let feature = self.editor.finish();
                return self.publish(feature);
            }
            Message::Sent(kind, result) => {
                self.pending -= 1;
                if kind != Kind::Pin {
                    self.editor.saving = false;
                    if result.is_ok() {
                        self.editor = Editor::new(Kind::Pin);
                    }
                }
                if let Err(e) = result {
                    eprintln!("Map upload: {e}");
                    self.send_failed = true;
                }
                return self.sync();
            }
            Message::Loaded(key, handle) => {
                if self.loading.remove(&key) && self.map.tiles().any(|(k, _)| k == key) {
                    if let Some(image) = handle {
                        self.tiles.insert(key, image);
                    } else {
                        self.failed.insert(key);
                    }
                }
                return self.load_tiles();
            }
            Message::RetryTiles => self.failed.clear(),
            Message::Resize(size) => self.map.size = map_size(size),
            Message::Zoom(step, anchor) => self.map.zoom(step, anchor),
            Message::Pan(delta) => self.map.pan(delta),
            Message::Select(index) => {
                self.selected = index;
                self.map.center(self.features[index].anchor());
            }
            Message::CursorMoved(pos) => {
                self.cursor_pos = pos;
                return Task::none();
            }
            Message::CycleCoordFormat => {
                self.coord_format = self.coord_format.next();
                return Task::none();
            }
            Message::ToggleGrid => {
                self.show_grid = !self.show_grid;
                return Task::none();
            }
            Message::GotoInput(val) => {
                self.goto_input = val;
                return Task::none();
            }
            Message::SubmitGoto => {
                if let Some(vertex) = coords::parse_coord(&self.goto_input) {
                    self.map.center_vertex(vertex);
                } else {
                    return Task::none();
                }
            }
            Message::CycleBasemap => {
                self.basemaps.cycle();
                self.tiles.clear();
                self.loading.clear();
                self.failed.clear();
            }
            Message::CycleBasemapOpacity => {
                self.basemaps.cycle_opacity();
                return Task::none();
            }
            Message::ToggleOverlays => {
                self.overlay = if self.overlay == Overlay::Overlays {
                    Overlay::None
                } else {
                    Overlay::Overlays
                };
                return Task::none();
            }
            Message::OverlayPathInput(val) => {
                self.overlay_path = val;
                return Task::none();
            }
            Message::ImportOverlayFile => {
                let path = std::path::PathBuf::from(self.overlay_path.trim());
                match self.overlays.import_file(&path) {
                    Ok(count) => {
                        self.overlay_status = Some(format!("Imported {count} features"));
                        self.overlay_path.clear();
                    }
                    Err(err) => {
                        self.overlay_status = Some(err);
                    }
                }
                return Task::none();
            }
            Message::ToggleLayer(idx) => {
                self.overlays.toggle(idx);
                return Task::none();
            }
            Message::RemoveLayer(idx) => {
                self.overlays.remove(idx);
                return Task::none();
            }
            Message::ExportGeoJson => {
                let data = gis::export_geojson(&self.features);
                self.overlay_status = match std::fs::write("otak-map-export.geojson", data) {
                    Ok(()) => Some("Exported otak-map-export.geojson".to_owned()),
                    Err(e) => Some(format!("Export failed: {e}")),
                };
                return Task::none();
            }
            Message::ExportKml => {
                let data = gis::export_kml("OTAK Map", &self.features);
                self.overlay_status = match std::fs::write("otak-map-export.kml", data) {
                    Ok(()) => Some("Exported otak-map-export.kml".to_owned()),
                    Err(e) => Some(format!("Export failed: {e}")),
                };
                return Task::none();
            }
            Message::ToggleTrails => {
                self.show_trails = !self.show_trails;
                return Task::none();
            }
            Message::ToggleSelfSa => {
                self.overlay = if self.overlay == Overlay::SelfSa {
                    Overlay::None
                } else {
                    Overlay::SelfSa
                };
                return Task::none();
            }
            Message::SelfCallsign(val) => {
                self.self_callsign = val;
                return Task::none();
            }
            Message::SelfTeam(val) => {
                self.self_team = val;
                return Task::none();
            }
            Message::SelfLat(val) => {
                self.self_lat = val;
                return Task::none();
            }
            Message::SelfLon(val) => {
                self.self_lon = val;
                return Task::none();
            }
            Message::BroadcastSelfSa => {
                if let (Ok(lat), Ok(lon)) = (
                    self.self_lat.trim().parse::<f64>(),
                    self.self_lon.trim().parse::<f64>(),
                ) && lat.is_finite()
                    && lon.is_finite()
                    && lat.abs() <= 90.0
                    && lon.abs() <= 180.0
                {
                    let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
                    let ev = tactical::self_sa_event(&tactical::SelfPosition {
                        uid: "otak-map-gui",
                        callsign: self.self_callsign.trim(),
                        team: self.self_team.trim(),
                        role: "Team Member",
                        lat,
                        lon,
                        hae: 0.0,
                        now,
                        stale_secs: 300,
                    });
                    self.live.apply(&ev);
                    self.map.center_vertex(Vertex { lat, lon });
                    return Task::perform(live::send_event(ev), Message::ChatSent);
                }
                return Task::none();
            }
            Message::ContactFilter(val) => {
                self.contact_filter = val;
                return Task::none();
            }
            Message::TogglePackages => {
                self.overlay = if self.overlay == Overlay::Packages {
                    Overlay::None
                } else {
                    Overlay::Packages
                };
                return Task::none();
            }
            Message::PkgPathInput(val) => {
                self.pkg_path = val;
                return Task::none();
            }
            Message::ImportDataPkg => {
                let path = std::path::PathBuf::from(self.pkg_path.trim());
                match self.missions.import_datapkg_file(&path) {
                    Ok((name, feats)) => {
                        let count = feats.len();
                        self.overlays.layers.push(gis::OverlayLayer {
                            name: format!("Pkg: {name}"),
                            visible: true,
                            features: feats,
                        });
                        self.pkg_status = Some(format!("Imported {name} ({count} features)"));
                        self.pkg_path.clear();
                    }
                    Err(err) => {
                        self.pkg_status = Some(err);
                    }
                }
                return Task::none();
            }
            Message::ExportDataPkg => {
                match missions::export_features_datapkg("OTAK Map Package", &self.features) {
                    Ok(zip) => {
                        self.pkg_status = match std::fs::write("otak-map-package.zip", zip) {
                            Ok(()) => Some("Exported otak-map-package.zip".to_owned()),
                            Err(e) => Some(format!("Write failed: {e}")),
                        };
                    }
                    Err(err) => self.pkg_status = Some(err),
                }
                return Task::none();
            }
            Message::MissionNameInput(val) => {
                self.mission_input = val;
                return Task::none();
            }
            Message::AddMission => {
                self.missions.subscribe(&self.mission_input);
                self.mission_input.clear();
                return Task::none();
            }
            Message::ToggleMission(idx) => {
                self.missions.toggle_mission(idx);
                return Task::none();
            }
            Message::ToggleMeasure => {
                self.measure.active = !self.measure.active;
                if !self.measure.active {
                    self.measure.points.clear();
                }
                return Task::none();
            }
            Message::ClearMeasure => {
                self.measure.points.clear();
                return Task::none();
            }
            Message::ToggleAlerts => {
                self.overlay = if self.overlay == Overlay::Alerts {
                    Overlay::None
                } else {
                    Overlay::Alerts
                };
                return Task::none();
            }
            Message::TriggerEmergency(kind) => {
                let lat = self.self_lat.trim().parse::<f64>().unwrap_or(38.8977);
                let lon = self.self_lon.trim().parse::<f64>().unwrap_or(-77.0365);
                let uid = format!("otak-map-emerg-{}", uuid::Uuid::new_v4());
                let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
                let ev = alerts::emergency_event(
                    &uid,
                    self.self_callsign.trim(),
                    kind,
                    Vertex { lat, lon },
                    now,
                );
                self.alerts.active_beacon_uid = Some(uid);
                self.alerts.ingest(&ev);
                return Task::perform(live::send_event(ev), Message::ChatSent);
            }
            Message::CancelEmergency => {
                if let Some(uid) = self.alerts.active_beacon_uid.take() {
                    let lat = self.self_lat.trim().parse::<f64>().unwrap_or(38.8977);
                    let lon = self.self_lon.trim().parse::<f64>().unwrap_or(-77.0365);
                    let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
                    let ev = alerts::emergency_event(
                        &uid,
                        self.self_callsign.trim(),
                        alerts::EmergencyKind::Cancel,
                        Vertex { lat, lon },
                        now,
                    );
                    self.alerts.ingest(&ev);
                    return Task::perform(live::send_event(ev), Message::ChatSent);
                }
                return Task::none();
            }
            Message::AckAlert(uid) => {
                self.alerts.acknowledge(&uid);
                return Task::none();
            }
            Message::FocusAlert(pos) => {
                self.map.center_vertex(pos);
            }
            Message::ClearResolvedAlerts => {
                self.alerts.clear_resolved();
                return Task::none();
            }
        }
        let visible: HashSet<_> = self.map.tiles().map(|(key, _)| key).collect();
        self.tiles.retain(|key, _| visible.contains(key));
        self.failed.retain(|key| visible.contains(key));
        self.load_tiles()
    }

    fn send_chat(&mut self) -> Task<Message> {
        let key = draft_key(self.conversation.as_deref());
        let text = self
            .drafts
            .get(&key)
            .map(|draft| draft.trim().to_owned())
            .unwrap_or_default();
        if text.is_empty() {
            return Task::none();
        }
        let target = self
            .conversation
            .as_deref()
            .filter(|room| self.connections.known_channels.iter().any(|c| c == room))
            .map_or_else(
                || chat_target(self.conversation.as_deref(), &self.live),
                str::to_owned,
            );
        let now = otak_cot::CotTime::now().unwrap_or(otak_cot::CotTime::UNIX_EPOCH);
        let event = otak_cot::geochat::message(&target, "OTAK-MAP", "otak-map-gui", &text, now);
        self.chat.push_mine(&event, &target, &text);
        self.drafts.insert(key, String::new());
        if target != "All" {
            self.chat.clear_unread_for(&target);
        }
        Task::perform(live::send_event(event), Message::ChatSent)
    }

    fn contacts_panel(&self) -> Element<'_, Message> {
        let query = self.contact_filter.trim().to_ascii_lowercase();
        let mut groups: std::collections::BTreeMap<&str, Vec<&live::LiveUnit>> =
            std::collections::BTreeMap::new();
        for unit in self.live.units.values() {
            if !query.is_empty() {
                let matches = unit.callsign.to_ascii_lowercase().contains(&query)
                    || unit.uid.to_ascii_lowercase().contains(&query)
                    || unit
                        .group
                        .as_deref()
                        .is_some_and(|g| g.to_ascii_lowercase().contains(&query))
                    || unit
                        .role
                        .as_deref()
                        .is_some_and(|r| r.to_ascii_lowercase().contains(&query));
                if !matches {
                    continue;
                }
            }
            groups
                .entry(unit.group.as_deref().unwrap_or("No group"))
                .or_default()
                .push(unit);
        }
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for unit in self.live.units.values() {
            *counts.entry(unit.callsign.as_str()).or_default() += 1;
        }
        let mut list = column![].spacing(4);
        for (name, mut units) in groups {
            units.sort_by(|a, b| a.callsign.cmp(&b.callsign).then(a.uid.cmp(&b.uid)));
            list = list.push(text(name).size(14).color(color!(0x9e_cb_ff)));
            for unit in units {
                let duplicate = counts.get(unit.callsign.as_str()).copied().unwrap_or(0) > 1;
                let unread = self.chat.unread_for(&unit.uid);
                let label = contact_label(&unit.callsign, &unit.uid, duplicate, unread);
                list = list.push(
                    button(text(label).size(14))
                        .on_press(Message::SelectLive(Some(unit.uid.clone())))
                        .style(button::text)
                        .width(Fill),
                );
            }
        }
        let mut rooms = row![
            button("All")
                .style(button::secondary)
                .on_press(Message::SelectLive(None)),
        ]
        .spacing(4);
        for ch in &self.connections.known_channels {
            let unread = self.chat.unread_for(ch);
            let label = if unread > 0 {
                format!("{ch} ({unread})")
            } else {
                ch.clone()
            };
            rooms = rooms.push(
                button(text(label).size(12))
                    .style(button::secondary)
                    .on_press(Message::SelectLive(Some(ch.clone()))),
            );
        }
        container(
            column![
                row![
                    text("Contacts & Rooms").size(18),
                    horizontal_space(),
                    button("×")
                        .on_press(Message::ToggleContacts)
                        .style(button::text)
                ]
                .align_y(Alignment::Center),
                rooms,
                text_input("Filter callsign / team…", &self.contact_filter)
                    .on_input(Message::ContactFilter),
                iced::widget::scrollable(list),
            ]
            .spacing(6),
        )
        .width(320)
        .padding(12)
        .style(container::rounded_box)
        .into()
    }

    fn connections_panel(&self) -> Element<'_, Message> {
        let active = self.connections.active();
        let mut profiles_row = row![].spacing(6);
        for (idx, profile) in self.connections.profiles.iter().enumerate() {
            let selected = idx == self.connections.active_index;
            profiles_row = profiles_row.push(
                button(text(&profile.name).size(13))
                    .style(if selected {
                        button::primary
                    } else {
                        button::secondary
                    })
                    .on_press(Message::SelectProfile(idx)),
            );
        }
        let mut channels = row![].spacing(6);
        for ch in &self.connections.known_channels {
            let on = active.active_channels.contains(ch);
            channels = channels.push(
                button(text(ch).size(12))
                    .style(if on {
                        button::primary
                    } else {
                        button::secondary
                    })
                    .on_press(Message::ToggleChannel(ch.clone())),
            );
        }
        container(
            column![
                row![
                    text("Connections").size(18),
                    horizontal_space(),
                    button("×")
                        .on_press(Message::ToggleConnections)
                        .style(button::text)
                ]
                .align_y(Alignment::Center),
                profiles_row,
                text_input("host:port", &active.address).on_input(Message::SetProfileAddress),
                row![
                    button(if active.use_tls {
                        "TLS: On"
                    } else {
                        "TLS: Off (plain)"
                    })
                    .style(button::secondary)
                    .on_press(Message::ToggleProfileTls),
                ],
                text("Active Channels").size(14).color(color!(0x9e_cb_ff)),
                channels,
            ]
            .spacing(8),
        )
        .width(340)
        .padding(12)
        .style(container::rounded_box)
        .into()
    }

    fn inspector_panel(&self) -> Element<'_, Message> {
        let Some(feat) = self.features.get(self.selected) else {
            return Space::new(0, 0).into();
        };
        let uid = inspector::feature_uid(feat);
        let meta = self.objects.metadata.get(&uid);
        let name = meta.map_or("", |m| m.name.as_str());
        let remarks = meta.map_or("", |m| m.remarks.as_str());
        container(
            column![
                row![
                    text("Object Inspector").size(18),
                    horizontal_space(),
                    button("×")
                        .on_press(Message::ToggleInspector)
                        .style(button::text)
                ]
                .align_y(Alignment::Center),
                text(format!("UID: {uid}")).size(11),
                text_input("Name / Callsign", name).on_input(Message::InspectName),
                text_input("Remarks", remarks).on_input(Message::InspectRemarks),
                row![
                    text_input("Lat", &self.inspect_lat).on_input(Message::InspectLat),
                    text_input("Lon", &self.inspect_lon).on_input(Message::InspectLon),
                ]
                .spacing(6),
                row![
                    button("Move / Save").on_press(Message::ApplyInspectMove),
                    button("Delete")
                        .style(button::danger)
                        .on_press(Message::DeleteSelected),
                ]
                .spacing(8),
            ]
            .spacing(8),
        )
        .width(340)
        .padding(12)
        .style(container::rounded_box)
        .into()
    }

    fn overlays_panel(&self) -> Element<'_, Message> {
        let mut layers = column![].spacing(6);
        for (idx, layer) in self.overlays.layers.iter().enumerate() {
            layers = layers.push(
                row![
                    button(if layer.visible { "Hide" } else { "Show" })
                        .style(if layer.visible {
                            button::primary
                        } else {
                            button::secondary
                        })
                        .on_press(Message::ToggleLayer(idx)),
                    text(format!("{} ({})", layer.name, layer.features.len())).size(13),
                    horizontal_space(),
                    button("×")
                        .style(button::text)
                        .on_press(Message::RemoveLayer(idx)),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        let mut content = column![
            row![
                text("GIS Overlays").size(18),
                horizontal_space(),
                button("×")
                    .on_press(Message::ToggleOverlays)
                    .style(button::text)
            ]
            .align_y(Alignment::Center),
            row![
                text_input("Path to .geojson or .kml", &self.overlay_path)
                    .on_input(Message::OverlayPathInput)
                    .on_submit(Message::ImportOverlayFile),
                button("Import").on_press(Message::ImportOverlayFile),
            ]
            .spacing(6),
            row![
                button("Export GeoJSON")
                    .style(button::secondary)
                    .on_press(Message::ExportGeoJson),
                button("Export KML")
                    .style(button::secondary)
                    .on_press(Message::ExportKml),
            ]
            .spacing(6),
            layers,
        ]
        .spacing(8);
        if let Some(status) = &self.overlay_status {
            content = content.push(text(status).size(12).color(color!(0x9e_cb_ff)));
        }
        container(content)
            .width(340)
            .padding(12)
            .style(container::rounded_box)
            .into()
    }

    fn self_sa_panel(&self) -> Element<'_, Message> {
        container(
            column![
                row![
                    text("Self-SA Broadcast").size(18),
                    horizontal_space(),
                    button("×")
                        .on_press(Message::ToggleSelfSa)
                        .style(button::text)
                ]
                .align_y(Alignment::Center),
                text_input("Callsign", &self.self_callsign).on_input(Message::SelfCallsign),
                text_input("Team / Group", &self.self_team).on_input(Message::SelfTeam),
                row![
                    text_input("Lat", &self.self_lat).on_input(Message::SelfLat),
                    text_input("Lon", &self.self_lon).on_input(Message::SelfLon),
                ]
                .spacing(6),
                button("Broadcast Self-SA").on_press(Message::BroadcastSelfSa),
            ]
            .spacing(8),
        )
        .width(340)
        .padding(12)
        .style(container::rounded_box)
        .into()
    }

    fn packages_panel(&self) -> Element<'_, Message> {
        let mut mission_rows = column![].spacing(6);
        for (idx, m) in self.missions.missions.iter().enumerate() {
            mission_rows = mission_rows.push(
                row![
                    button(if m.subscribed { "Subbed" } else { "Paused" })
                        .style(if m.subscribed {
                            button::primary
                        } else {
                            button::secondary
                        })
                        .on_press(Message::ToggleMission(idx)),
                    text(format!("{} ({})", m.name, m.items.len())).size(13),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        let mut content = column![
            row![
                text("Packages & Missions").size(18),
                horizontal_space(),
                button("×")
                    .on_press(Message::TogglePackages)
                    .style(button::text)
            ]
            .align_y(Alignment::Center),
            row![
                text_input("Path to .zip Data Package", &self.pkg_path)
                    .on_input(Message::PkgPathInput)
                    .on_submit(Message::ImportDataPkg),
                button("Import").on_press(Message::ImportDataPkg),
            ]
            .spacing(6),
            button("Export Current Map (.zip)")
                .style(button::secondary)
                .on_press(Message::ExportDataPkg),
            text("Mission Subscriptions")
                .size(14)
                .color(color!(0x9e_cb_ff)),
            row![
                text_input("Mission feed name", &self.mission_input)
                    .on_input(Message::MissionNameInput)
                    .on_submit(Message::AddMission),
                button("Subscribe").on_press(Message::AddMission),
            ]
            .spacing(6),
            mission_rows,
        ]
        .spacing(8);
        if let Some(status) = &self.pkg_status {
            content = content.push(text(status).size(12).color(color!(0x9e_cb_ff)));
        }
        container(content)
            .width(340)
            .padding(12)
            .style(container::rounded_box)
            .into()
    }

    fn alerts_panel(&self) -> Element<'_, Message> {
        let mut rows = column![].spacing(6);
        for item in &self.alerts.items {
            let status = if item.cancelled {
                "CANCELLED"
            } else if item.acknowledged {
                "ACK"
            } else {
                "ACTIVE"
            };
            rows = rows.push(
                row![
                    text(format!(
                        "[{status}] {} · {}",
                        item.callsign, item.kind_label
                    ))
                    .size(12),
                    horizontal_space(),
                    button("Go")
                        .style(button::secondary)
                        .on_press(Message::FocusAlert(Vertex {
                            lat: item.lat,
                            lon: item.lon,
                        })),
                    button("Ack")
                        .style(button::secondary)
                        .on_press(Message::AckAlert(item.uid.clone())),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
        let mut actions = row![
            button("911 Alert")
                .style(button::danger)
                .on_press(Message::TriggerEmergency(alerts::EmergencyKind::Alert911)),
            button("TIC")
                .style(button::danger)
                .on_press(Message::TriggerEmergency(
                    alerts::EmergencyKind::TroopsInContact
                )),
            button("Ring Bell")
                .style(button::danger)
                .on_press(Message::TriggerEmergency(
                    alerts::EmergencyKind::RingTheBell
                )),
        ]
        .spacing(6);
        if self.alerts.active_beacon_uid.is_some() {
            actions = actions.push(
                button("Cancel Beacon")
                    .style(button::secondary)
                    .on_press(Message::CancelEmergency),
            );
        }
        container(
            column![
                row![
                    text("Emergency Alerts").size(18),
                    horizontal_space(),
                    button("×")
                        .on_press(Message::ToggleAlerts)
                        .style(button::text)
                ]
                .align_y(Alignment::Center),
                actions,
                rows,
                button("Clear Resolved")
                    .style(button::secondary)
                    .on_press(Message::ClearResolvedAlerts),
            ]
            .spacing(8),
        )
        .width(360)
        .padding(12)
        .style(container::rounded_box)
        .into()
    }

    #[expect(clippy::too_many_lines, reason = "side panel dispatch and chat view")]
    fn panel(&self) -> Element<'_, Message> {
        if self.overlay == Overlay::Alerts {
            return self.alerts_panel();
        }
        if self.overlay == Overlay::Packages {
            return self.packages_panel();
        }
        if self.overlay == Overlay::SelfSa {
            return self.self_sa_panel();
        }
        if self.overlay == Overlay::Overlays {
            return self.overlays_panel();
        }
        if self.overlay == Overlay::Inspector {
            return self.inspector_panel();
        }
        if self.overlay == Overlay::Connections {
            return self.connections_panel();
        }
        if self.overlay == Overlay::Contacts {
            return self.contacts_panel();
        }
        if self.overlay != Overlay::Chat {
            return Space::new(0, 0).into();
        }
        let unit = self
            .conversation
            .as_ref()
            .and_then(|uid| self.live.units.get(uid));
        let mut lines = column![].spacing(4);
        let room = unit
            .map(|unit| unit.uid.as_str())
            .or(self.conversation.as_deref());
        for entry in self.chat.recent_for(room, 8) {
            let prefix = if entry.mine {
                "me"
            } else {
                entry.from.as_str()
            };
            lines = lines.push(
                text(format!(
                    "[{}] {prefix}: {}",
                    entry.time_label,
                    entry.text.chars().take(80).collect::<String>()
                ))
                .size(13),
            );
        }
        let title = unit.map_or_else(
            || self.conversation.as_deref().unwrap_or("All chat"),
            |unit| unit.callsign.as_str(),
        );
        let mut panel = column![
            row![
                text(title).size(18),
                horizontal_space(),
                button("×")
                    .on_press(Message::ToggleChat)
                    .style(button::text)
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(6);
        if let Some(unit) = unit {
            panel = panel
                .push(text(&unit.uid).size(12))
                .push(text(format!("{:.5}, {:.5}", unit.lat, unit.lon)).size(13));
            let mut telemetry = Vec::new();
            if let Some(course) = unit.course_deg {
                telemetry.push(format!("HDG {course:.0}°"));
            }
            if let Some(speed) = unit.speed_mps {
                telemetry.push(format!("{speed:.1} m/s"));
            }
            if let Some(batt) = unit.battery_pct {
                telemetry.push(format!("BAT {batt}%"));
            }
            if !telemetry.is_empty() {
                panel = panel.push(
                    text(telemetry.join(" · "))
                        .size(12)
                        .color(color!(0x9e_cb_ff)),
                );
            }
            panel = panel.push(
                text(format!(
                    "stale in {} min · {} trail pts",
                    (unit.stale - jiff::Timestamp::now().as_millisecond()).max(0) / 60_000,
                    unit.trail.len()
                ))
                .size(12),
            );
        }
        panel = panel.push(lines);
        if let Some(error) = &self.chat_error {
            panel = panel.push(text(error).size(13).color(color!(0xff_be_90)));
        }
        panel = panel.push(
            row![
                text_input(
                    "Message…",
                    self.drafts
                        .get(&draft_key(self.conversation.as_deref()))
                        .map_or("", String::as_str)
                )
                .on_input(Message::ChatInput)
                .on_submit(Message::SendChat),
                button("Send").on_press_maybe(
                    self.drafts
                        .get(&draft_key(self.conversation.as_deref()))
                        .is_some_and(|draft| !draft.trim().is_empty())
                        .then_some(Message::SendChat)
                ),
            ]
            .spacing(6),
        );
        container(panel)
            .width(320)
            .padding(12)
            .style(container::rounded_box)
            .into()
    }

    #[expect(clippy::too_many_lines, reason = "top toolbar layout")]
    fn header(&self) -> Element<'_, Message> {
        let base = if self.send_failed {
            "Send failed"
        } else if self.pending > 0 {
            "Sending…"
        } else {
            self.status
        };
        let status = if self.live.units.is_empty() {
            base.to_owned()
        } else {
            let callsigns: Vec<&str> = self
                .live
                .units
                .values()
                .map(|unit| unit.callsign.as_str())
                .collect();
            format!(
                "{base} · {} live · {}",
                self.live.units.len(),
                callsigns.join(", ")
            )
        };
        let status = if self.chat.unread == 0 {
            status
        } else {
            format!("{status} · {} unread", self.chat.unread)
        };
        let accent = if status.starts_with("Connected") {
            color!(0x83_e2_be)
        } else {
            color!(0xff_ca_82)
        };
        let chat_label = if self.chat.unread == 0 {
            "Chat".to_owned()
        } else {
            format!("Chat ({})", self.chat.unread)
        };
        let mut toolbar = row![
            self.editor.tools(),
            text(status).size(15).color(accent),
            button(text(chat_label)).on_press(Message::ToggleChat),
            button("Contacts").on_press(Message::ToggleContacts),
            button("Connect").on_press(Message::ToggleConnections),
            button("Inspect")
                .on_press_maybe((!self.features.is_empty()).then_some(Message::ToggleInspector)),
            button("Overlays")
                .style(button::secondary)
                .on_press(Message::ToggleOverlays),
            button("Trails")
                .style(if self.show_trails {
                    button::primary
                } else {
                    button::secondary
                })
                .on_press(Message::ToggleTrails),
            button("Self-SA")
                .style(button::secondary)
                .on_press(Message::ToggleSelfSa),
            button("Packages")
                .style(button::secondary)
                .on_press(Message::TogglePackages),
            button("Measure")
                .style(if self.measure.active {
                    button::primary
                } else {
                    button::secondary
                })
                .on_press(Message::ToggleMeasure),
            button(text(if self.alerts.unacknowledged_count() == 0 {
                "Alerts".to_owned()
            } else {
                format!("Alerts ({})", self.alerts.unacknowledged_count())
            }))
            .style(if self.alerts.unacknowledged_count() > 0 {
                button::danger
            } else {
                button::secondary
            })
            .on_press(Message::ToggleAlerts),
            button("Ring 500m")
                .style(button::secondary)
                .on_press_maybe((!self.features.is_empty()).then_some(Message::DropRangeRing)),
            button(text(format!(
                "Style: {}",
                shapes::DrawStyle::PALETTE[self.style_index].name
            )))
            .style(button::secondary)
            .on_press(Message::CycleStyle),
            button(text(format!("Map: {}", self.basemaps.active().name)))
                .style(button::secondary)
                .on_press(Message::CycleBasemap),
            button(text(format!("Dim: {:.0}%", self.basemaps.opacity * 100.0)))
                .style(button::secondary)
                .on_press(Message::CycleBasemapOpacity),
            button("Grid")
                .style(if self.show_grid {
                    button::primary
                } else {
                    button::secondary
                })
                .on_press(Message::ToggleGrid),
            text_input("Go to lat, lon", &self.goto_input)
                .on_input(Message::GotoInput)
                .on_submit(Message::SubmitGoto)
                .width(140),
            horizontal_space()
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        if self.network.cache_only {
            toolbar = toolbar.push(
                text(if self.failed.is_empty() {
                    "Cache only"
                } else {
                    "Cache incomplete"
                })
                .size(14),
            );
        } else if !self.failed.is_empty() {
            let label = if self.tiles.values().any(|t| t.stale) {
                "Cached · retry"
            } else {
                "Retry tiles"
            };
            toolbar = toolbar.push(button(label).on_press(Message::RetryTiles));
        } else if !self.loading.is_empty() {
            toolbar = toolbar.push(text("Loading tiles…").size(14));
        }
        toolbar
            .push(
                button("−")
                    .on_press_maybe((self.map.zoom > 2).then_some(Message::Zoom(-1, None)))
                    .style(button::secondary),
            )
            .push(text(format!("Z{}", self.map.zoom)).size(14))
            .push(
                button("+")
                    .on_press_maybe((self.map.zoom < 19).then_some(Message::Zoom(1, None)))
                    .style(button::secondary),
            )
            .padding([0, 16])
            .height(HEADER)
            .into()
    }

    fn view(&self) -> Element<'_, Message> {
        let surface = stack![
            Space::new(Fill, Fill),
            canvas(map::Base(self)).width(Fill).height(Fill),
            canvas(self).width(Fill).height(Fill),
            container(self.panel())
                .width(Fill)
                .height(Fill)
                .align_x(Alignment::End)
                .padding(8)
        ];
        let mut footer = row![]
            .spacing(10)
            .padding([0, 16])
            .height(FOOTER)
            .align_y(Alignment::Center);
        if self.measure.active {
            footer = footer
                .push(
                    text(self.measure.summary())
                        .size(14)
                        .color(color!(0xff_c1_07)),
                )
                .push(
                    button("Clear")
                        .style(button::secondary)
                        .on_press(Message::ClearMeasure),
                );
        } else if self.editor.kind != Kind::Pin {
            footer = footer.push(self.editor.controls());
        } else if let Some(feature) = self.features.get(self.selected) {
            let pin = feature.anchor();
            footer = footer
                .push(
                    button("‹")
                        .on_press_maybe(self.selected.checked_sub(1).map(Message::Select))
                        .style(button::secondary),
                )
                .push(
                    text(format!(
                        "{:?} {} / {}",
                        feature.kind(),
                        self.selected + 1,
                        self.features.len()
                    ))
                    .size(15),
                )
                .push(
                    button("›")
                        .on_press_maybe(
                            (self.selected + 1 < self.features.len())
                                .then_some(Message::Select(self.selected + 1)),
                        )
                        .style(button::secondary),
                )
                .push(
                    button(text(format!("{:.6}, {:.6}", pin.lat, pin.lon)).size(15))
                        .on_press(Message::Select(self.selected))
                        .style(button::text),
                );
        } else {
            footer = footer
                .push(text("Click to drop a pin   ·   Drag to pan   ·   Scroll to zoom").size(15));
        }
        if let Some(notice) = &self.fence_notice {
            footer = footer.push(text(notice).size(13).color(color!(0xff_90_60)));
        }
        let coord_readout = self.cursor_pos.map_or_else(
            || "—".to_owned(),
            |v| coords::format_coord(v.lat, v.lon, self.coord_format),
        );
        let scale_label = coords::scale_bar_label(self.map.center_lat(), self.map.zoom, 100.0);
        footer = footer
            .push(horizontal_space())
            .push(
                button(text(self.coord_format.label()).size(12))
                    .style(button::secondary)
                    .on_press(Message::CycleCoordFormat),
            )
            .push(text(coord_readout).size(13))
            .push(text(format!("Scale: {scale_label}")).size(13))
            .push(text(self.basemaps.active().attribution.as_str()).size(14));
        container(column![self.header(), surface, footer]).into()
    }
}

#[cfg(test)]
mod tests {
    use super::{LiveFeed, chat_target, contact_label, draft_key};

    #[test]
    fn conversation_target_falls_back_when_peer_is_gone() {
        let mut live = LiveFeed::default();
        let now = otak_cot::CotTime::from_unix_ms(1).unwrap();
        let event = otak_cot::Event::builder("UNIT-A", "a-f-G-U-C")
            .time(now)
            .point(otak_cot::Point {
                lat: 1.,
                lon: 2.,
                hae: 0.,
                ce: 0.,
                le: 0.,
            })
            .build()
            .unwrap();
        live.apply(&event);
        assert_eq!(chat_target(Some("UNIT-A"), &live), "UNIT-A");
        assert_eq!(chat_target(Some("UNIT-B"), &live), "All");
        assert_eq!(chat_target(None, &live), "All");
        assert_eq!(draft_key(Some("UNIT-A")), "UNIT-A");
        assert_ne!(draft_key(Some("UNIT-A")), draft_key(Some("UNIT-B")));
    }

    #[test]
    fn contact_label_shows_uid_suffix_and_unread() {
        assert_eq!(contact_label("ALPHA-1", "unit-a", false, 0), "ALPHA-1");
        assert_eq!(
            contact_label("ALPHA-1", "unit-a", true, 0),
            "ALPHA-1 · it-a"
        );
        assert_eq!(
            contact_label("ALPHA-1", "unit-a", true, 2),
            "ALPHA-1 · it-a (2)"
        );
    }
}
