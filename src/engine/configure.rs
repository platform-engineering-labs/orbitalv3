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
    orbital::Orbital,
    template::{In, Of, render, roots},
};
use crate::{
    Action, Error, PackageName, Reference, Result, Template,
    tree::{Facts, PROPERTIES, SYS, Setting, TREE},
};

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
    fn rendered(&self, names: &[Reference]) -> Result<Vec<Rendered>> {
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
        let told: Vec<(String, Setting)> = state
            .settings()?
            .into_iter()
            .filter(|(namespace, _)| ![TREE, PROPERTIES, SYS].contains(&namespace.as_str()))
            .collect();
        let platform = self.tree.config().platform;
        let within = In {
            root: self.tree.root().display().to_string(),
            os: platform.os().to_string(),
            arch: platform.arch().to_string(),
            properties: self
                .intent()?
                .map(|intent| intent.properties)
                .unwrap_or_default(),
        };
        let machine = Facts::gather().settings();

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
            for action in record.manifest.contents() {
                let Action::Template(template) = action else {
                    continue;
                };
                let place = self.tree.root().join(template.source.as_str());
                let source = std::fs::read_to_string(&place).map_err(|error| {
                    Error::InvalidTree(format!(
                        "the template {} of {package} cannot be read: {error}. Run `ops tree repair`",
                        template.source
                    ))
                })?;
                let named = format!("{} of {package}", template.source);
                written.push((
                    template.clone(),
                    render(&source, &reads, &named)?.into_bytes(),
                ));
            }
            if !written.is_empty() {
                all.push((package, written));
            }
        }
        Ok(all)
    }

    /// What configuring would write, with nothing written: every file that
    /// a template of the packages `names` name would write, or of every
    /// installed package where none is named.
    ///
    /// # Errors
    ///
    /// As [`Orbital::configure`], but that nothing is written.
    pub fn plan_configure(&self, names: &[Reference]) -> Result<Vec<Written>> {
        let mut all = Vec::new();
        for (package, written) in self.rendered(names)? {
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
        self.tree.writable()?;
        let rendered = self.rendered(names)?;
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
