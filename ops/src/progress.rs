//! What is shown of what is being done, on standard error.
//!
//! To a person at a terminal, what is being done is shown as it is done and
//! then gives way to a line that says it was done: a spinner while a
//! repository is refreshed, a bar for each archive that is fetched, and a
//! spinner for each package that is put in or taken out. What is left on the
//! screen is short. Otherwise it is a line for each thing, as it has always
//! been.
//!
//! What is shown is of the process and not of a tree, so that whatever else
//! writes to the terminal can have it out of the way first: see [`settle`]
//! and [`line`].

use crate::out::{Mark, Out, pad};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use orbital::{
    engine::{Event, Progress},
    tree::Change,
};
use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

/// What is being shown at a terminal, if anything is.
struct Live {
    out: Out,
    all: MultiProgress,
    /// The repository that is being refreshed, and since when.
    refreshing: Option<(ProgressBar, Instant)>,
    /// The archives that are being fetched, each by its id.
    fetching: BTreeMap<String, ProgressBar>,
    /// Since when archives have been fetched, and how many came.
    fetched: Option<(Instant, usize)>,
    /// The operation that is being done.
    doing: Option<ProgressBar>,
    /// Whether a line was said that stays on the screen.
    said: std::cell::Cell<bool>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn live() -> std::sync::MutexGuard<'static, Option<Live>> {
    // what is shown is still to be put away where something panicked
    LIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Say a line on standard error, above whatever is being shown.
pub fn line(text: &str) {
    match live().as_ref() {
        Some(live) => live.say(text),
        None => eprintln!("{text}"),
    }
}

/// Put away what is being shown, before something else is said or asked:
/// what was being done is taken to be done with.
pub fn settle() {
    if let Some(live) = live().as_mut() {
        live.settle();
    }
}

/// Whether a line was said at the terminal that is still on it: so that what
/// is said next can be set off from it.
pub fn said() -> bool {
    live().as_ref().is_some_and(|live| live.said.get())
}

/// How long something took, as `0.4s`.
fn took(since: Instant) -> String {
    format!("{:.1}s", since.elapsed().as_secs_f64())
}

impl Live {
    fn active(&self) -> bool {
        self.refreshing.is_some() || !self.fetching.is_empty() || self.doing.is_some()
    }

    /// A spinner with `text` beside it.
    fn spinner(&self, text: String) -> ProgressBar {
        let bar = self.all.add(ProgressBar::new_spinner());
        let mut style = ProgressStyle::with_template(match self.out.has_color() {
            true => "{spinner:.cyan} {msg}",
            false => "{spinner} {msg}",
        })
        .unwrap_or_else(|_| ProgressStyle::default_spinner());
        if !self.out.has_unicode() {
            style = style.tick_chars("|/-\\ ");
        }
        bar.set_style(style);
        bar.set_message(text);
        bar.enable_steady_tick(Duration::from_millis(90));
        bar
    }

    /// A line that says a step finished, and how long it took.
    fn finished(&self, text: &str, since: Instant) {
        let said = format!(
            "{} {}  {}",
            self.out.mark(Mark::Ok),
            pad(text, 52),
            self.out.faint(&took(since))
        );
        self.say(&said);
    }

    /// Say a line: above what is being shown, or where nothing is, as any
    /// line is said. What shows the bars says a line with nothing after it
    /// where it has no bar to draw beneath, which would leave the next
    /// thing that is said on the same line.
    fn say(&self, text: &str) {
        self.said.set(true);
        match self.active() {
            true => {
                let _ = self.all.println(text);
            }
            false => eprintln!("{text}"),
        }
    }

    /// Say that the archives that were fetched have come, where any were.
    fn fetched(&mut self) {
        for (_, bar) in std::mem::take(&mut self.fetching) {
            bar.finish_and_clear();
        }
        if let Some((since, count)) = self.fetched.take()
            && count > 0
        {
            let packages = if count == 1 { "package" } else { "packages" };
            self.finished(
                &format!("Downloaded and verified {count} {packages}"),
                since,
            );
        }
    }

    fn settle(&mut self) {
        if let Some((bar, _)) = self.refreshing.take() {
            bar.finish_and_clear();
        }
        self.fetched();
        if let Some(bar) = self.doing.take() {
            bar.finish_and_clear();
        }
    }

    fn event(&mut self, event: &Event<'_>) {
        match event {
            Event::Refreshing { repository } => {
                self.settle();
                let text = format!("Refreshing {}", self.out.name(&repository.to_string()));
                self.refreshing = Some((self.spinner(text), Instant::now()));
            }
            Event::Refreshed(refreshed) => {
                if let Some((bar, since)) = self.refreshing.take() {
                    bar.finish_and_clear();
                    // one that could not be is said by what warns of it
                    if refreshed.platforms.is_ok() {
                        let name = self.out.name(&refreshed.repository.to_string());
                        self.finished(&format!("Refreshed {name}"), since);
                    }
                }
            }
            Event::Fetching { id, fetched, size } => {
                self.fetched.get_or_insert((Instant::now(), 0));
                let key = id.to_string();
                if !self.fetching.contains_key(&key) {
                    let bar = self.all.add(ProgressBar::new(*size));
                    let template = match (self.out.has_color(), self.out.has_unicode()) {
                        (true, true) => {
                            "  {spinner:.cyan} {msg} {bar:20.cyan/8} {bytes:>10} / {total_bytes:<10} {bytes_per_sec:>12}  eta {eta}"
                        }
                        (true, false) => {
                            "  {spinner:.cyan} {msg} [{bar:20.cyan/8}] {bytes:>10} / {total_bytes:<10} {bytes_per_sec:>12}  eta {eta}"
                        }
                        (false, _) => {
                            "  {spinner} {msg} [{bar:20}] {bytes:>10} / {total_bytes:<10} {bytes_per_sec:>12}  eta {eta}"
                        }
                    };
                    let mut style = ProgressStyle::with_template(template)
                        .unwrap_or_else(|_| ProgressStyle::default_bar());
                    style = match self.out.has_unicode() {
                        true => style.progress_chars("━━━"),
                        false => style.progress_chars("=> ").tick_chars("|/-\\ "),
                    };
                    bar.set_style(style);
                    let name = format!("{} {}", id.name().name.as_str(), id.version().release());
                    bar.set_message(pad(&name, 22));
                    bar.enable_steady_tick(Duration::from_millis(90));
                    self.fetching.insert(key.clone(), bar);
                }
                if let Some(bar) = self.fetching.get(&key) {
                    bar.set_length(*size);
                    bar.set_position(*fetched);
                }
            }
            Event::Verified { id } => {
                if let Some(bar) = self.fetching.remove(&id.to_string()) {
                    bar.finish_and_clear();
                }
                if let Some((_, count)) = self.fetched.as_mut() {
                    *count += 1;
                }
            }
            Event::Doing {
                operation,
                place,
                of,
            } => {
                self.fetched();
                let doing = match operation.change {
                    Change::Install => "Installing",
                    Change::Remove => "Removing",
                };
                let text = format!(
                    "{doing} {} {}",
                    self.out.name(operation.package.name().name.as_str()),
                    self.out.faint(&format!("{place}/{of}"))
                );
                match &self.doing {
                    Some(bar) => bar.set_message(text),
                    None => self.doing = Some(self.spinner(text)),
                }
            }
            Event::Done { place, of, .. } => {
                if place == of
                    && let Some(bar) = self.doing.take()
                {
                    bar.finish_and_clear();
                }
            }
            // one that was in the cache, and what is not known of here
            _ => {}
        }
    }
}

/// Shows a refresh, what is fetched and what a transaction does, on standard
/// error: as it happens at a terminal, and as lines otherwise.
pub struct Shown {
    rich: bool,
}

impl Shown {
    pub fn new(out: &Out) -> Shown {
        let rich = out.is_rich_err();
        if rich {
            let mut live = live();
            if live.is_none() {
                *live = Some(Live {
                    out: out.for_err(),
                    all: MultiProgress::new(),
                    refreshing: None,
                    fetching: BTreeMap::new(),
                    fetched: None,
                    doing: None,
                    said: std::cell::Cell::new(false),
                });
            }
        }
        Shown { rich }
    }
}

impl Drop for Shown {
    /// What was being shown when something failed is taken away before the
    /// error is said.
    fn drop(&mut self) {
        settle();
    }
}

impl Progress for Shown {
    fn event(&mut self, event: &Event<'_>) {
        if self.rich {
            if let Some(live) = live().as_mut() {
                live.event(event);
            }
            return;
        }
        match event {
            Event::Refreshing { repository } => eprintln!("refreshing {repository}"),
            Event::Fetching { id, fetched: 0, .. } => eprintln!("fetching {id}"),
            Event::Verified { id } => eprintln!("verified {id}"),
            Event::Done {
                operation,
                place,
                of,
            } => {
                let did = match operation.change {
                    Change::Install => "installed",
                    Change::Remove => "removed",
                };
                eprintln!("{did} {} ({place}/{of})", operation.package);
            }
            _ => {}
        }
    }
}
