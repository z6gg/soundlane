use ratatui::Frame;
use ratatui::widgets::{Block, Borders, Paragraph};
use crate::app::App;
use crate::theme;

pub fn render(f: &mut Frame, app: &App) {
    let err = app.host_error.clone().unwrap_or_default();
    let text = format!("Host setup\nsource: {:?}\nbitrate: {}\nerror: {}", app.apps, app.bitrate, err);
    let p = Paragraph::new(text).block(Block::default().borders(Borders::ALL).title(" Host Setup "));
    f.render_widget(p, f.area());
}
