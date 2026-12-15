use clap::Parser;
use crossterm::event::{self, Event as TermEvent};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use otak_cot::CotTime;
use otak_net::{ConnectionConfig, connect};
use otak_tui::{TuiApp, render};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::io;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(name = "otak-tui", about = "Terminal UI client for TAK streams")]
struct Args {
    /// Target TAK server `host:port` (plain TCP for local dev; omit for offline preview).
    #[arg(long)]
    connect: Option<String>,
    /// Local callsign displayed in the Connection Manager.
    #[arg(long, default_value = "OTAK-TUI")]
    callsign: String,
    /// Local client UID.
    #[arg(long, default_value = "OTAK-TUI-1")]
    uid: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let endpoint = args.connect.clone().unwrap_or_else(|| "offline".into());
    let mut app = TuiApp::new(args.uid, args.callsign, endpoint);

    let mut conn = if let Some(addr) = args.connect {
        app.client.begin_connect();
        if let Ok(c) = connect(&ConnectionConfig {
            address: addr,
            tls: None,
        })
        .await
        {
            app.client
                .on_connected(c.server_uid().map(ToOwned::to_owned));
            Some(c)
        } else {
            app.client.on_disconnected();
            None
        }
    } else {
        None
    };

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let run_result = run_loop(&mut terminal, &mut app, conn.as_mut()).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    run_result
}

async fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut TuiApp,
    mut conn: Option<&mut otak_net::Connection>,
) -> Result<(), Box<dyn std::error::Error>> {
    while !app.should_quit {
        terminal.draw(|frame| render(app, frame))?;
        if event::poll(Duration::from_millis(50))?
            && let TermEvent::Key(key) = event::read()?
        {
            app.handle_key(key);
        }
        if let Some(stream) = conn.as_deref_mut()
            && let Ok(Ok(payload)) =
                tokio::time::timeout(Duration::from_millis(10), stream.next()).await
        {
            let now = CotTime::now().unwrap_or(CotTime::UNIX_EPOCH);
            app.ingest_event(payload.event(), now);
        }
    }
    Ok(())
}
