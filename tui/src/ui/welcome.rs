use crate::app::App;
use crate::theme;
use ratatui::layout::Alignment;
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

pub fn render(f: &mut Frame, _app: &App) {
    let text = "Welcome to soundlane\n\nn host setup  s toggle stun  H host  J join  Q quit";
    let p = Paragraph::new(text)
        .block(Block::default().borders(Borders::ALL).title(" Welcome "))
        .alignment(Alignment::Center)
        .style(theme::base());
    f.render_widget(p, f.area());
}
