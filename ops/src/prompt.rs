//! What a person is asked: to go on, and which package a short name means.

use crate::{Failure, Result, out::Out};
use orbital::{PackageName, Reference, engine::Chooser};

/// Ask whether to go on, unless `--yes` said so already. Where nobody can be
/// asked, that is an error which names the flag.
pub fn confirm(out: &Out, yes: bool, question: &str) -> Result<()> {
    if yes {
        return Ok(());
    }
    if !out.is_interactive() {
        return Err(Failure::Advised(
            format!("confirmation required: {question}"),
            "pass `--yes` to proceed without a prompt".to_string(),
        ));
    }
    // what was being shown is put away before anything is asked
    crate::progress::settle();
    let colorful = dialoguer::theme::ColorfulTheme::default();
    let plain = dialoguer::theme::SimpleTheme;
    let theme: &dyn dialoguer::theme::Theme = match out.has_color() {
        true => &colorful,
        false => &plain,
    };
    let answer = dialoguer::Confirm::with_theme(theme)
        .with_prompt(question)
        .default(false)
        .interact()
        .map_err(|error| Failure::Usage(error.to_string()))?;
    match answer {
        true => Ok(()),
        false => Err(Failure::Declined),
    }
}

/// Who chooses when a name without a publisher is more than one package: the
/// person at the terminal, or nobody.
pub struct Ask {
    pub interactive: bool,
}

impl Chooser for Ask {
    fn choose(
        &mut self,
        name: &Reference,
        candidates: &[PackageName],
    ) -> orbital::Result<Option<PackageName>> {
        if !self.interactive {
            return Ok(None);
        }
        let shown: Vec<String> = candidates.iter().map(ToString::to_string).collect();
        let chosen = dialoguer::Select::new()
            .with_prompt(format!("{name} matches more than one package; select one"))
            .items(&shown)
            .default(0)
            .interact_opt()
            .map_err(|error| orbital::Error::Io(std::io::Error::other(error.to_string())))?;
        Ok(chosen.map(|index| candidates[index].clone()))
    }
}
