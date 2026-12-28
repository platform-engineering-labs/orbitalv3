//! What is shown of what is being done.

use indicatif::{ProgressBar, ProgressStyle};
use orbital::{
    engine::{Event, Progress},
    tree::Change,
};

/// Shows a refresh, what is fetched and what a transaction does, on standard
/// error: as it happens at a terminal, and as lines otherwise.
pub struct Shown {
    interactive: bool,
    bar: Option<ProgressBar>,
}

impl Shown {
    pub fn new(interactive: bool) -> Shown {
        Shown {
            interactive,
            bar: None,
        }
    }

    fn line(&mut self, text: String) {
        match &self.bar {
            Some(bar) => bar.println(text),
            None => eprintln!("{text}"),
        }
    }
}

impl Drop for Shown {
    /// A bar that was not finished, since what it showed failed, is taken
    /// away before the error is said.
    fn drop(&mut self) {
        if let Some(bar) = self.bar.take() {
            bar.finish_and_clear();
        }
    }
}

impl Progress for Shown {
    fn event(&mut self, event: &Event<'_>) {
        match event {
            Event::Refreshing { repository } => self.line(format!("refreshing {repository}")),
            Event::Fetching { id, fetched, size } => {
                if !self.interactive {
                    if *fetched == 0 {
                        self.line(format!("fetching {id}"));
                    }
                    return;
                }
                let bar = self.bar.get_or_insert_with(|| {
                    let bar = ProgressBar::new(*size);
                    if let Ok(style) =
                        ProgressStyle::with_template("{msg} {bar:30} {bytes}/{total_bytes}")
                    {
                        bar.set_style(style);
                    }
                    bar.set_message(format!("fetching {id}"));
                    bar
                });
                bar.set_length(*size);
                bar.set_position(*fetched);
            }
            Event::Verified { id } => {
                if let Some(bar) = self.bar.take() {
                    bar.finish_and_clear();
                }
                self.line(format!("verified {id}"));
            }
            Event::Done {
                operation,
                place,
                of,
            } => {
                let did = match operation.change {
                    Change::Install => "installed",
                    Change::Remove => "removed",
                };
                self.line(format!("{did} {} ({place}/{of})", operation.package));
            }
            _ => {}
        }
    }
}
