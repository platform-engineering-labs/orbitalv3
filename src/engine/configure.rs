//! Configuring a tree: making what was built ready to run.
//!
//! Applying builds the base: packages are fetched, verified and unpacked.
//! Configuring does each package's actions of the second phase, which are
//! its templates: each is evaluated with what the tree was told, the
//! package, the tree and the machine, and what it comes to is written where
//! it says.
//!
//! It needs the tree and the machine, and nothing else: no repository is
//! read and nothing is fetched. So a tree is built on one machine and
//! configured on another.

use super::{
    intent::{Asked, Intent, properties_of, work_out},
    orbital::Orbital,
    template::{In, Of, render, roots},
    treefile::{TreeTemplate, Treefile, unknown_property},
};
use crate::{
    Action, Error, PackageName, Reference, Result, Template,
    tree::{Facts, PROPERTIES, SYS, Setting, TREE},
};
use std::collections::BTreeMap;

/// A file a template writes when a tree is configured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The package whose template it is.
    pub package: PackageName,
    /// The name of the template.
    pub name: String,
    /// Where it is written, in the tree.
    pub path: String,
    /// Whether what is there now is not what is written: it is not there,
    /// or is something else.
    pub changed: bool,
}

/// What the templates of one package came to.
type Rendered = (PackageName, Vec<(Template, Vec<u8>)>);

impl Orbital {
    /// Evaluate the templates of the installed packages `names` name, or of
    /// every one where none is named: what each comes to, with nothing
    /// written. Packages are in the order of their names.
    ///
    /// Everything is evaluated, so one template that cannot be is the
    /// error, whatever the others came to.
    fn rendered(&self, names: &[Reference], told_anew: Option<&Intent>) -> Result<Vec<Rendered>> {
        let state = self.tree.state()?;
        let mut packages: Vec<PackageName> = match names.is_empty() {
            true => state
                .installed()?
                .iter()
                .map(|package| package.header().package_name())
                .collect(),
            false => {
                let mut held = super::names::Held::of(&self.tree);
                let mut resolved = Vec::new();
                for name in names {
                    let chooser = &mut self.chooser.borrow_mut();
                    resolved.push(held.resolve(name, super::orbital::chooser_of(chooser))?);
                }
                resolved
            }
        };
        packages.sort();
        packages.dedup();

        // what a template reads, but for the package it is of: found once
        let mut told: Vec<(String, Setting)> = state
            .settings()?
            .into_iter()
            .filter(|(namespace, _)| ![TREE, PROPERTIES, SYS].contains(&namespace.as_str()))
            .collect();
        // The intent is the tree's, or the one it would have with what is
        // given now, which is not recorded yet: then each namespace it says
        // is what it says, in the place of what the tree has of it.
        let intent = match told_anew {
            Some(intent) => Some(intent.clone()),
            None => self.intent()?,
        };
        if let Some(anew) = told_anew {
            told.retain(|(namespace, _)| !anew.said.config.contains_key(namespace));
            for (namespace, settings) in &anew.said.config {
                told.extend(settings.iter().map(|one| (namespace.clone(), one.clone())));
            }
            told.sort();
        }
        let platform = self.tree.config().platform;
        let within = In {
            root: self.tree.root().display().to_string(),
            os: platform.os().to_string(),
            arch: platform.arch().to_string(),
            properties: intent
                .as_ref()
                .map(|intent| intent.properties.clone())
                .unwrap_or_default(),
        };
        let machine = Facts::gather().settings();
        // the tree's own templates, which its Treefiles said
        let own = intent
            .map(|intent| intent.said.templates)
            .unwrap_or_default();
        if names.is_empty() {
            for template in &own {
                if !packages.contains(&template.package) {
                    log::warn!(
                        "the template {} is of {}, which is not installed: it is passed over",
                        template.name,
                        template.package
                    );
                }
            }
        }

        let mut all = Vec::new();
        for package in packages {
            let Some(record) = state.get(&package)? else {
                return Err(Error::NotInstalled(package.to_string()));
            };
            let header = record.manifest.header();
            let of = Of {
                name: header.name.to_string(),
                publisher: header.publisher.to_string(),
                // the release, without when it was built
                version: header.version.release().to_string(),
            };
            let reads = roots(&told, &of, &within, &machine);
            let mut written = Vec::new();
            let theirs: Vec<&TreeTemplate> = own
                .iter()
                .filter(|template| template.package == package)
                .collect();
            for action in record.manifest.contents() {
                let Action::Template(template) = action else {
                    continue;
                };
                // One of the tree's own of this name is in its place: its
                // text, and where it is written and how where it says.
                let (template, source, named) = match theirs
                    .iter()
                    .find(|own| own.name == template.name)
                {
                    Some(own) => (
                        Template {
                            path: own.path.clone().unwrap_or_else(|| template.path.clone()),
                            owner: own.owner.clone().unwrap_or_else(|| template.owner.clone()),
                            group: own.group.clone().unwrap_or_else(|| template.group.clone()),
                            // The package's mode, without the bits that make
                            // what is written run as its owner: those are for
                            // what the package wrote, which is signed, and
                            // this text is not.
                            mode: own.mode.unwrap_or_else(|| {
                                format!("{:04o}", template.mode.bits() & 0o777)
                                    .parse()
                                    .expect("a mode")
                            }),
                            ..template.clone()
                        },
                        own.text.clone(),
                        format!("{} of {package}, which is the tree's own", own.name),
                    ),
                    None => {
                        let place = self.tree.root().join(template.source.as_str());
                        let source = std::fs::read_to_string(&place).map_err(|error| {
                                Error::InvalidTree(format!(
                                    "the template {} of {package} cannot be read: {error}. Run `ops tree repair`",
                                    template.source
                                ))
                            })?;
                        let named = format!("{} of {package}", template.source);
                        (template.clone(), source, named)
                    }
                };
                written.push((template, render(&source, &reads, &named)?.into_bytes()));
            }
            // and those of the tree's own that the package has none of
            for own in &theirs {
                let has = record.manifest.contents().any(|action| {
                    matches!(action, Action::Template(template) if template.name == own.name)
                });
                if has {
                    continue;
                }
                let Some(path) = own.path.clone() else {
                    return Err(Error::InvalidTreefile(format!(
                        "the template {} of {package} does not say where it is written, and {package} has no template of that name to say it",
                        own.name
                    )));
                };
                let root = || "root".parse().expect("root is an owner");
                let template = Template {
                    // it has no file of the package's: it is its own
                    source: path.clone(),
                    path,
                    owner: own.owner.clone().unwrap_or_else(root),
                    group: own.group.clone().unwrap_or_else(root),
                    mode: own.mode.unwrap_or_else(|| "0644".parse().expect("a mode")),
                    name: own.name.clone(),
                };
                let named = format!("{} of {package}, which is the tree's own", own.name);
                written.push((template, render(&own.text, &reads, &named)?.into_bytes()));
            }
            // in the order of where they are written, whichever they are
            written.sort_by(|a, b| a.0.path.cmp(&b.0.path));
            if !written.is_empty() {
                all.push((package, written));
            }
        }
        Ok(all)
    }

    /// The intent the tree would have with `given` for the properties that
    /// are given when a tree is configured, and what it would keep of what
    /// its properties were given: nothing, where nothing is given. Nothing
    /// is recorded.
    fn told_anew(
        &self,
        given: &BTreeMap<String, String>,
    ) -> Result<Option<(Intent, Vec<Setting>)>> {
        if given.is_empty() {
            return Ok(None);
        }
        let Some(recorded) = self.intent()? else {
            return Err(Error::NoIntent(
                "no Treefile has been applied to the tree, so it has no property to give"
                    .to_string(),
            ));
        };
        let properties = properties_of(&recorded)?;
        for name in given.keys() {
            match properties.iter().find(|property| property.name == *name) {
                None => return Err(unknown_property(name, &properties)),
                Some(property) if !property.runtime => {
                    return Err(Error::InvalidTreefile(format!(
                        "the property {name} is not given when a tree is configured: it is not marked @Runtime, and is given when a Treefile is applied"
                    )));
                }
                Some(_) => {}
            }
        }
        let asked = Asked {
            given: given.clone(),
            ..Default::default()
        };
        let outcome = work_out(Some(&recorded), &self.properties()?, &asked, "")?;
        // what may differ is what the tree is told, and its templates
        let rest = |said: &Treefile| Treefile {
            config: Default::default(),
            templates: Vec::new(),
            ..said.clone()
        };
        let (was, now) = (rest(&recorded.said), rest(&outcome.intent.said));
        if was != now {
            let mut changed = Vec::new();
            if (was.os, was.arch) != (now.os, now.arch) {
                changed.push("the platform");
            }
            if (was.security, was.history) != (now.security, now.history) {
                changed.push("the tree's own settings");
            }
            if (&was.repositories, &was.named) != (&now.repositories, &now.named) {
                changed.push("the repositories");
            }
            if was.packages != now.packages {
                changed.push("the packages");
            }
            let names: Vec<&str> = given.keys().map(String::as_str).collect();
            return Err(Error::InvalidTreefile(format!(
                "given {}, the tree's Treefiles would change {}: what is given when a tree is configured changes only what the tree is told. Give it with `ops apply`",
                names.join(", "),
                changed.join(" and ")
            )));
        }
        Ok(Some((outcome.intent, outcome.keep)))
    }

    /// What configuring would write, with nothing written: every file that
    /// a template of the packages `names` name would write, or of every
    /// installed package where none is named.
    ///
    /// # Errors
    ///
    /// As [`Orbital::configure`], but that nothing is written.
    pub fn plan_configure(&self, names: &[Reference]) -> Result<Vec<Written>> {
        self.plan_configure_given(names, &BTreeMap::new())
    }

    /// [`Orbital::plan_configure`], with values for the properties that are
    /// given when a tree is configured: see [`Orbital::configure_given`].
    /// Nothing is recorded of them.
    pub fn plan_configure_given(
        &self,
        names: &[Reference],
        given: &BTreeMap<String, String>,
    ) -> Result<Vec<Written>> {
        let anew = self.told_anew(given)?;
        let mut all = Vec::new();
        for (package, written) in self.rendered(names, anew.as_ref().map(|(intent, _)| intent))? {
            for (template, text) in written {
                let place = self.tree.root().join(template.path.as_str());
                let same = std::fs::symlink_metadata(&place).is_ok_and(|found| found.is_file())
                    && std::fs::read(&place).is_ok_and(|there| there == text);
                all.push(Written {
                    package: package.clone(),
                    name: template.name,
                    path: template.path.to_string(),
                    changed: !same,
                });
            }
        }
        Ok(all)
    }

    /// Configure the installed packages `names` name, or every one where
    /// none is named: evaluate each one's templates and write what they
    /// come to. What was written is what is given.
    ///
    /// - **A template reads** what the tree was told, as `cfg`; the package
    ///   it is of, as `pkg`; the tree, as `tree`; and what the machine is,
    ///   as `sys`. It reads nothing else.
    /// - **Everything is evaluated before anything is written:** where one
    ///   template cannot be, nothing is written, and the tree is as it was.
    /// - **What is written is the package's.** It is recorded with its
    ///   digest, so that it is verified, and it goes when the package does.
    ///   One that was changed by hand is written over.
    ///
    /// # Errors
    ///
    /// - [`Error::ReadOnly`] if the tree was opened to read.
    /// - What resolving a name gives, and [`Error::NotInstalled`].
    /// - [`Error::InvalidTree`] where a template's file is not in the tree,
    ///   and where a path a template writes is another package's.
    /// - [`Error::InvalidTemplate`] and [`Error::Pkl`] where a template
    ///   cannot be evaluated, with the template and its line.
    pub fn configure(&mut self, names: &[Reference]) -> Result<Vec<Written>> {
        self.configure_given(names, &BTreeMap::new())
    }

    /// Configure, with values for the properties that are given when a tree
    /// is configured, each by the name it is given by: those a Treefile
    /// marks `@Runtime`.
    ///
    /// - **The Treefiles the tree's intent is from are evaluated again**
    ///   with what is given, and with what was given before for the rest.
    /// - **Only what the tree is told, and its templates, are taken** of
    ///   what they then say, with what the properties came to. Where
    ///   anything else would differ, the packages or the repositories or
    ///   what the tree is, nothing is done and that is the error: a
    ///   property that those follow from is given when a Treefile is
    ///   applied.
    /// - **What was given is kept,** so that the tree is configured again
    ///   with it where none is given.
    /// - Everything is evaluated before anything is recorded or written.
    ///
    /// # Errors
    ///
    /// As [`Orbital::configure`], and:
    /// - [`Error::NoIntent`] where the tree has no intent.
    /// - [`Error::NotReplayable`] where a Treefile of the intent cannot be
    ///   evaluated again.
    /// - [`Error::InvalidTreefile`] for a name that is no property, for a
    ///   property that is not given when a tree is configured, and where
    ///   what is given would change more than what the tree is told.
    pub fn configure_given(
        &mut self,
        names: &[Reference],
        given: &BTreeMap<String, String>,
    ) -> Result<Vec<Written>> {
        self.tree.writable()?;
        let anew = self.told_anew(given)?;
        let rendered = self.rendered(names, anew.as_ref().map(|(intent, _)| intent))?;
        // What would stop any of it being written is looked for before
        // anything is recorded or written: so that where one cannot be,
        // the tree is as it was, and what it keeps is what it kept.
        // Two packages' templates do not write one path: neither has
        // written yet, so it is found here, of all of them together.
        let mut writes: BTreeMap<&str, &crate::PackageName> = BTreeMap::new();
        for (package, written) in &rendered {
            for (template, _) in written {
                // two of one package's are found with the rest of what
                // is looked for of it
                if let Some(other) = writes.insert(template.path.as_str(), package)
                    && other != package
                {
                    return Err(Error::InvalidTree(format!(
                        "{} cannot be written: templates of {other} and of {package} both write it",
                        template.path
                    )));
                }
            }
        }
        for (package, written) in &rendered {
            let templates: Vec<&Template> = written.iter().map(|(template, _)| template).collect();
            self.tree.check_rendered(package, &templates)?;
        }
        if let Some((intent, keep)) = &anew {
            let before = self.intent()?;
            let mut state = self.tree.state()?;
            state.set_intent(Some(&intent.record()))?;
            state.set_config(PROPERTIES, keep)?;
            for (namespace, settings) in &intent.said.config {
                state.set_config(namespace, settings)?;
            }
            let was = before.as_ref().map(|intent| &intent.said.config);
            for namespace in was.into_iter().flat_map(|was| was.keys()) {
                if !intent.said.config.contains_key(namespace) {
                    state.set_config(namespace, &[])?;
                }
            }
        }
        let mut all = Vec::new();
        for (package, written) in rendered {
            let changed = self.tree.write_rendered(&package, &written)?;
            for ((template, _), changed) in written.into_iter().zip(changed) {
                all.push(Written {
                    package: package.clone(),
                    name: template.name,
                    path: template.path.to_string(),
                    changed,
                });
            }
        }
        Ok(all)
    }
}
