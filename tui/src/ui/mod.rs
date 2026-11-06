pub mod dashboard;
pub mod ended;
pub mod exchange;
pub mod host_setup;
pub mod join;
pub mod modal;
pub mod welcome;

use crate::app::App;
use crate::screens::Screen;
use crate::theme;
use crate::ui::welcome::centered_rect;
use ratatui::layout::Alignment;
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

pub fn draw(f: &mut Frame, app: &App) {
    match &app.screen {
        Screen::Welcome => welcome::render(f, app),
        Screen::HostSetup => host_setup::render(f, app),
        Screen::JoinSetup => join::render(f, app),
        Screen::Starting { message } => render_starting(f, message),
        Screen::ExchangeHost => exchange::render_host_exchange(f, app),
        Screen::ExchangeGuest => exchange::render_guest_exchange(f, app),
        Screen::Dashboard => dashboard::render(f, app),
        Screen::Ended { reason } => ended::render(f, reason),
    }

    if app.modal != crate::screens::Modal::None {
        modal::render(f, app);
    }
}

fn render_starting(f: &mut Frame, message: &str) {
    let area = centered_rect(54, 10, f.area());

    let block = Block::default()
        .title(" Please Wait ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme::border_focus());

    let inner = block.inner(area);
    f.render_widget(block, area);

    let text = format!("\n⏳ {message}\n\n[Esc] Cancel");
    let p = Paragraph::new(text)
        .alignment(Alignment::Center)
        .style(theme::primary());
    f.render_widget(p, inner);
}
