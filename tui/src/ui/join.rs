use crate::app::App;
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let err = app.join_error.clone().unwrap_or_default();
    let text = format!(
        "Join setup\ninvite: {}\ntrim: {}\nerror: {}",
        app.invite, app.trim, err
    );
    let p =
        Paragraph::new(text).block(Block::default().borders(Borders::ALL).title(" Join Setup "));
    f.render_widget(p, f.area());
}
