use crossterm::event::{KeyCode, KeyEvent};
use otak_client::{ClientState, SessionState};
use otak_cot::{CotTime, Event};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Row, Table, Tabs};
use std::collections::VecDeque;

const MAX_LOG_ENTRIES: usize = 200;

/// Active view in the `otak-tui` workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Contacts,
    Markers,
    Chat,
    Log,
    Connection,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::Contacts,
        Self::Markers,
        Self::Chat,
        Self::Log,
        Self::Connection,
    ];

    /// Short title displayed in the top tab bar.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Contacts => "1:Contacts",
            Self::Markers => "2:Markers",
            Self::Chat => "3:GeoChat",
            Self::Log => "4:CoT Log",
            Self::Connection => "5:Connection",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Contacts => 0,
            Self::Markers => 1,
            Self::Chat => 2,
            Self::Log => 3,
            Self::Connection => 4,
        }
    }

    const fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    const fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Interactive state for the terminal UI.
#[derive(Debug)]
pub struct TuiApp {
    pub client: ClientState,
    pub endpoint: String,
    pub tab: Tab,
    pub selected: usize,
    pub should_quit: bool,
    log: VecDeque<String>,
}

impl TuiApp {
    /// Create a new TUI app state for the given identity and target endpoint.
    #[must_use]
    pub fn new(
        uid: impl Into<String>,
        callsign: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Self {
        Self {
            client: ClientState::new(uid, callsign),
            endpoint: endpoint.into(),
            tab: Tab::Contacts,
            selected: 0,
            should_quit: false,
            log: VecDeque::with_capacity(MAX_LOG_ENTRIES),
        }
    }

    /// Ingest a `CoT` event into [`ClientState`] and append a summary line to the `CoT` log.
    pub fn ingest_event(&mut self, event: &Event, now: CotTime) {
        let outcome = self.client.ingest(event, now);
        if self.log.len() >= MAX_LOG_ENTRIES {
            self.log.pop_front();
        }
        self.log.push_back(format!(
            "{} | {} | {} ({:.4}, {:.4}) -> {:?}",
            event.time.unix_ms(),
            event.cot_type,
            event.uid,
            event.point.lat,
            event.point.lon,
            outcome
        ));
    }

    /// Recorded `CoT` log lines (oldest first).
    #[must_use]
    pub fn log_entries(&self) -> &VecDeque<String> {
        &self.log
    }

    /// Process one keyboard event.
    pub fn handle_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Tab => {
                self.tab = self.tab.next();
                self.selected = 0;
            }
            KeyCode::BackTab => {
                self.tab = self.tab.prev();
                self.selected = 0;
            }
            KeyCode::Char('1') => {
                self.tab = Tab::Contacts;
                self.selected = 0;
            }
            KeyCode::Char('2') => {
                self.tab = Tab::Markers;
                self.selected = 0;
            }
            KeyCode::Char('3') => {
                self.tab = Tab::Chat;
                self.selected = 0;
                for room in self.client.rooms().keys().cloned().collect::<Vec<_>>() {
                    self.client.mark_room_read(&room);
                }
            }
            KeyCode::Char('4') => {
                self.tab = Tab::Log;
                self.selected = 0;
            }
            KeyCode::Char('5') => {
                self.tab = Tab::Connection;
                self.selected = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = self.selected.saturating_add(1);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
            }
            _ => {}
        }
    }
}

/// Render the full `otak-tui` frame into `frame`.
pub fn render(app: &TuiApp, frame: &mut Frame<'_>) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(frame.area());

    render_tabs(app, frame, chunks[0]);
    match app.tab {
        Tab::Contacts => render_contacts(app, frame, chunks[1]),
        Tab::Markers => render_markers(app, frame, chunks[1]),
        Tab::Chat => render_chat(app, frame, chunks[1]),
        Tab::Log => render_log(app, frame, chunks[1]),
        Tab::Connection => render_connection(app, frame, chunks[1]),
    }
    render_status_bar(app, frame, chunks[2]);
}

fn render_tabs(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let titles: Vec<Line<'_>> = Tab::ALL.iter().map(|t| Line::from(t.title())).collect();
    let tabs = Tabs::new(titles)
        .block(Block::default().borders(Borders::ALL).title("otak-tui"))
        .select(app.tab.index())
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );
    frame.render_widget(tabs, area);
}

fn render_contacts(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let rows: Vec<Row<'_>> = app
        .client
        .units()
        .values()
        .map(|u| {
            Row::new(vec![
                u.callsign.clone(),
                u.team.clone().unwrap_or_else(|| "-".into()),
                u.cot_type.clone(),
                format!("{:.5}, {:.5}", u.lat, u.lon),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(25),
            Constraint::Percentage(15),
            Constraint::Percentage(25),
            Constraint::Percentage(35),
        ],
    )
    .header(
        Row::new(["Callsign", "Team", "Type", "Position"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!("Contacts ({})", app.client.units().len())),
    );
    frame.render_widget(table, area);
}

fn render_markers(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let rows: Vec<Row<'_>> = app
        .client
        .markers()
        .values()
        .map(|m| {
            Row::new(vec![
                m.label.clone(),
                if m.is_drawing { "Drawing" } else { "Pin" }.into(),
                m.cot_type.clone(),
                format!("{:.5}, {:.5}", m.lat, m.lon),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Percentage(25),
            Constraint::Percentage(15),
            Constraint::Percentage(25),
            Constraint::Percentage(35),
        ],
    )
    .header(
        Row::new(["Label", "Kind", "Type", "Position"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!("Markers ({})", app.client.markers().len())),
    );
    frame.render_widget(table, area);
}

fn render_chat(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let mut items = Vec::new();
    for room in app.client.rooms().values() {
        for msg in &room.messages {
            items.push(ListItem::new(format!(
                "[{}] {}: {}",
                room.name, msg.sender_callsign, msg.text
            )));
        }
    }
    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!("GeoChat (unread: {})", app.client.total_unread())),
    );
    frame.render_widget(list, area);
}

fn render_log(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let items: Vec<ListItem<'_>> = app
        .log
        .iter()
        .rev()
        .map(|line| ListItem::new(line.as_str()))
        .collect();
    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!("CoT Log ({})", app.log.len())),
    );
    frame.render_widget(list, area);
}

fn render_connection(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let state_text = match &app.client.session {
        SessionState::Disconnected => "Disconnected".into(),
        SessionState::Connecting => "Connecting".into(),
        SessionState::Connected { server_uid } => format!(
            "Connected (server: {})",
            server_uid.as_deref().unwrap_or("unknown")
        ),
        SessionState::Reconnecting { attempt } => format!("Reconnecting (attempt {attempt})"),
    };
    let text = vec![
        Line::from(format!("Callsign: {}", app.client.self_callsign)),
        Line::from(format!("UID:      {}", app.client.self_uid)),
        Line::from(format!("Endpoint: {}", app.endpoint)),
        Line::from(format!("Session:  {state_text}")),
    ];
    let panel = Paragraph::new(text).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Connection Manager"),
    );
    frame.render_widget(panel, area);
}

fn render_status_bar(app: &TuiApp, frame: &mut Frame<'_>, area: Rect) {
    let status = Line::from(vec![
        Span::styled(" q", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(":quit  "),
        Span::styled("Tab/1-5", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(":views  "),
        Span::raw(format!(
            "units={} markers={} unread={}",
            app.client.units().len(),
            app.client.markers().len(),
            app.client.total_unread()
        )),
    ]);
    frame.render_widget(Paragraph::new(status), area);
}
