//! What `ops` is asked: its commands and their arguments.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// The command line of Orbital, a packaging system.
#[derive(Debug, Parser)]
#[command(name = "ops")]
pub struct Cli {
    /// The tree to work on, where it is not the current one.
    #[arg(long, global = true, value_name = "PATH", env = "OPS_TREE")]
    pub tree: Option<PathBuf>,
    /// Say what is found and done as JSON, and ask nothing.
    #[arg(long, global = true)]
    pub json: bool,
    /// Answer yes to whatever would be asked.
    #[arg(short, long, global = true)]
    pub yes: bool,
    /// Say more of what is done: once for what is done, twice for how.
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,
    #[command(subcommand)]
    pub command: Command,
    /// Whether the tree was named to the command, and not in the environment
    /// or not at all: it is then passed on as it was where ops runs again.
    #[arg(skip)]
    pub tree_was_said: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Install packages: by name, as a file or from a URL.
    Install(Packages),
    /// Remove installed packages.
    Remove(Remove),
    /// Update installed packages, or all of them.
    Update(Names),
    /// Say what a change would do, and do nothing.
    Plan {
        #[command(subcommand)]
        change: Plan,
    },
    /// Make the tree be what a Treefile says.
    Apply {
        /// The Treefile.
        #[arg(default_value = "Treefile")]
        file: PathBuf,
    },
    /// Fetch the archives of packages into a directory, installing nothing.
    Fetch(Fetch),
    /// Keep installed packages as they are.
    Freeze(Names),
    /// Let frozen packages change again.
    Thaw(Names),
    /// List what is installed.
    List,
    /// Say how a package stands, or every package there is.
    Status {
        /// The package. Every package, without one.
        package: Option<String>,
    },
    /// Say what a package is.
    Info {
        /// The package: name or publisher/name.
        package: String,
    },
    /// List what an installed package has in the tree.
    Contents {
        /// The package: name or publisher/name.
        package: String,
    },
    /// Bring what the tree knows of its repositories up to date.
    Refresh,
    /// Trees: where packages are installed.
    Tree {
        #[command(subcommand)]
        command: Tree,
    },
    /// Transactions: the changes that were made to the tree.
    Transaction {
        #[command(subcommand)]
        command: Transaction,
    },
    /// The cache of what was fetched.
    Cache {
        #[command(subcommand)]
        command: Cache,
    },
    /// Repositories: where packages come from.
    Repo {
        #[command(subcommand)]
        command: Repo,
    },
    /// Publish archives to a repository.
    Publish(Publish),
    /// Yank a package from a repository: it is not published again.
    Yank {
        /// The package's id: publisher/name@version_buildtime.
        id: String,
        #[command(flatten)]
        of: OfRepository,
    },
    /// The channels of a package in a repository.
    Channel {
        #[command(subcommand)]
        command: Channel,
    },
    /// Archives: building, signing and reading a package's file.
    Opkg {
        #[command(subcommand)]
        command: Opkg,
    },
    /// The keys packages are signed with.
    Keypair {
        #[command(subcommand)]
        command: Keypair,
    },
    /// Programs that are fetched before there is an ops: what setup.sh finds in DNS.
    #[cfg(feature = "bootstrap")]
    Bootstrap {
        #[command(subcommand)]
        command: Bootstrap,
    },
    /// Say which version of ops this is.
    Version,
}

#[cfg(feature = "bootstrap")]
#[derive(Debug, Subcommand)]
pub enum Bootstrap {
    /// Put programs where they are fetched from, and publish their signatures in DNS.
    ///
    /// Each goes to <to>/<platform>/<name>@<version>, and which platform it is for is read
    /// from the program. It is signed with the publisher's key, which the key store has.
    Publish {
        /// The programs: one to a platform.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// The name they are published under.
        #[arg(long)]
        name: String,
        /// Their version: major.minor.patch, with or without a v.
        #[arg(long, env = "VERSION")]
        version: String,
        /// Where they are put: an s3 or file address.
        #[arg(long, value_name = "ADDRESS")]
        to: String,
        /// Where they are fetched from [default: https://, for a bucket named for its host].
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Withdraw every version older than the newest this many.
        #[arg(long, value_name = "COUNT")]
        keep: Option<usize>,
        /// The publisher. The one whose key is kept, where there is one.
        #[arg(long)]
        publisher: Option<String>,
        /// The platform of the one program, where it cannot be read from it.
        #[arg(long, value_name = "OS-ARCH")]
        platform: Option<String>,
        /// Say where each would be published, and publish nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// List the programs a publisher publishes under a name, from DNS.
    List {
        /// The publisher: its domain.
        publisher: String,
        /// The name the programs are published under.
        name: String,
    },
    /// Withdraw a version: its signatures, and with --to its programs.
    Remove {
        /// The name the programs are published under.
        #[arg(long)]
        name: String,
        /// The version to withdraw.
        #[arg(long)]
        version: String,
        /// Where its programs are, to delete them too.
        #[arg(long, value_name = "ADDRESS")]
        to: Option<String>,
        /// Where they are fetched from, where that does not follow from --to.
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// The publisher. The one whose key is kept, where there is one.
        #[arg(long)]
        publisher: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct Packages {
    /// Packages: name, publisher/name, either with @version, a file or a URL.
    #[arg(required = true)]
    pub packages: Vec<String>,
    /// Refresh first.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Debug, Args)]
pub struct Names {
    /// Packages: name or publisher/name.
    pub packages: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Remove {
    /// Packages: name or publisher/name.
    #[arg(required = true)]
    pub packages: Vec<String>,
    /// Remove what needs them too.
    #[arg(long)]
    pub dependents: bool,
}

#[derive(Debug, Subcommand)]
pub enum Plan {
    /// What installing would do.
    Install(Packages),
    /// What removing would do.
    Remove(Remove),
    /// What updating would do.
    Update(Names),
    /// What applying a Treefile would do.
    Apply {
        /// The Treefile.
        #[arg(default_value = "Treefile")]
        file: PathBuf,
    },
    /// What reversing a transaction would do.
    Reverse {
        /// The transaction's id.
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct Fetch {
    /// Packages: name or publisher/name, either with @version.
    #[arg(required = true)]
    pub packages: Vec<String>,
    /// Where the archives are put.
    #[arg(long, short, default_value = ".", value_name = "DIR")]
    pub output: PathBuf,
    /// The operating system to fetch for, where it is not the tree's.
    #[arg(long)]
    pub os: Option<String>,
    /// The architecture to fetch for, where it is not the tree's.
    #[arg(long)]
    pub arch: Option<String>,
    /// Refresh first.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Debug, Subcommand)]
pub enum Tree {
    /// Make a tree, and register it.
    Init {
        /// The name it is registered under.
        name: String,
        /// Where it is made.
        path: PathBuf,
        /// The operating system its packages are for, where it is not the machine's.
        #[arg(long)]
        os: Option<String>,
        /// The architecture its packages are for, where it is not the machine's.
        #[arg(long)]
        arch: Option<String>,
        /// Destroy the tree that is there, and make one in its place.
        #[arg(long, short)]
        force: bool,
    },
    /// Register a tree that is there.
    Add {
        /// The name it is registered under.
        name: String,
        /// Where it is.
        path: PathBuf,
    },
    /// List the trees that are registered.
    List,
    /// Make a tree the current one.
    Switch {
        /// The tree's name in the registry.
        name: String,
    },
    /// Forget a tree: nothing of it is deleted.
    Forget {
        /// The tree's name in the registry.
        name: String,
    },
    /// Destroy a tree: what packages put in it, and what Orbital keeps of it.
    Destroy {
        /// The tree. The current one, without a name.
        name: Option<String>,
        /// Delete the whole directory, whatever else is in it.
        #[arg(long)]
        nuke: bool,
    },
    /// Say how the tree is configured, or change it.
    Config {
        /// How what is installed is verified.
        #[arg(long, value_enum)]
        security: Option<SecurityArg>,
        /// How many transactions can be reversed.
        #[arg(long)]
        reversible: Option<u16>,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum SecurityArg {
    Default,
    Offline,
}

#[derive(Debug, Subcommand)]
pub enum Transaction {
    /// List the transactions, the newest last.
    List,
    /// Say what a transaction did.
    Show {
        /// The transaction's id.
        id: String,
    },
    /// Take up a transaction that did not finish.
    Retry {
        /// The transaction. The one that did not finish, without an id.
        id: Option<String>,
    },
    /// Close a transaction that did not finish, as it stands.
    Abandon {
        /// The transaction. The one that did not finish, without an id.
        id: Option<String>,
    },
    /// Undo what a transaction did.
    Reverse {
        /// The transaction's id.
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum Cache {
    /// Delete what the tree has no more use for.
    Clean,
    /// Delete everything in the cache.
    Clear,
}

/// Which repository of the tree's.
#[derive(Debug, Args)]
pub struct OfRepository {
    /// The repository: publisher/name. The tree's only one, where it has one.
    #[arg(long, value_name = "PUBLISHER/NAME")]
    pub repo: Option<String>,
    /// The platforms it is done to: every platform that has the package, without.
    #[arg(long, value_name = "OS-ARCH")]
    pub platform: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum Repo {
    /// Add a repository to the tree, by where it is.
    Add {
        /// Its address: a file, https or s3 URI that ends in publisher/name.
        address: String,
        /// The channels the tree takes from it.
        #[arg(long, short, required = true)]
        channel: Vec<String>,
        /// Where it is published to, where that is not where it is read.
        #[arg(long)]
        publish: Option<String>,
        /// Its place among the tree's repositories: a lower one comes first.
        #[arg(long, default_value_t = 0)]
        priority: u32,
        /// How many versions of a package it is pruned to. 0 prunes nothing.
        #[arg(long, default_value_t = 0)]
        prune: u32,
    },
    /// Take a repository out of the tree.
    Remove {
        /// The repository: publisher/name.
        #[arg(value_name = "PUBLISHER/NAME")]
        name: String,
    },
    /// List the tree's repositories.
    List,
    /// List what a repository has.
    Contents {
        /// The repository: publisher/name. The tree's only one, without.
        #[arg(value_name = "PUBLISHER/NAME")]
        name: Option<String>,
        /// Every platform and channel, read from the repository now.
        #[arg(long)]
        all: bool,
    },
    /// Make a repository, where there is none.
    ///
    /// By where it is to be, which needs no tree:
    ///
    ///   ops repo init s3://bucket/path/publisher/name
    ///   ops repo init file:///srv/repos/publisher/name
    ///
    /// or by its name, for a repository of the tree's, which is made where the tree's entry
    /// for it says it is published to.
    #[command(verbatim_doc_comment)]
    Init {
        /// Where the repository is made: an s3 or file address that ends in publisher/name.
        /// Or a repository of the tree's, as publisher/name: the tree's only one, without.
        #[arg(value_name = "ADDRESS | PUBLISHER/NAME")]
        name: Option<String>,
    },
    /// Empty a repository: everything in it is deleted.
    Reset {
        /// The repository: publisher/name. The tree's only one, without.
        #[arg(value_name = "PUBLISHER/NAME")]
        name: Option<String>,
    },
    /// Prune a repository to as many versions as its entry says.
    Prune(OfRepository),
    /// Compare a repository's archives with what it lists.
    Check(OfRepository),
    /// Make a repository list what it has.
    Repair(OfRepository),
    /// Delete the archives a repository does not list.
    Gc(OfRepository),
}

#[derive(Debug, Args)]
pub struct Publish {
    /// The archives.
    #[arg(required = true)]
    pub archives: Vec<PathBuf>,
    /// The channels they are published to.
    #[arg(long, short, required = true)]
    pub channel: Vec<String>,
    /// The repository: publisher/name. The tree's only one, where it has one.
    #[arg(long, value_name = "PUBLISHER/NAME")]
    pub repo: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum Channel {
    /// Put a package in a channel.
    Add {
        /// The package's id: publisher/name@version_buildtime.
        id: String,
        /// The channel.
        channel: String,
        #[command(flatten)]
        of: OfRepository,
    },
    /// Take a package out of a channel. From its last, it is removed.
    Remove {
        /// The package's id: publisher/name@version_buildtime.
        id: String,
        /// The channel.
        channel: String,
        #[command(flatten)]
        of: OfRepository,
    },
}

#[derive(Debug, Subcommand)]
pub enum Opkg {
    /// Build an archive from an Opkgfile.
    ///
    /// What goes into the package is what is in `dist/` beside the Opkgfile,
    /// laid out as it is to be in a tree: `dist/bin/tool` is the package's
    /// `bin/tool`. --target-path says another directory.
    Build {
        /// The Opkgfile.
        #[arg(default_value = "Opkgfile")]
        file: PathBuf,
        /// Where what goes into the package is [default: dist/ beside the Opkgfile].
        #[arg(long, value_name = "DIR")]
        target_path: Option<PathBuf>,
        /// Where the archive is put.
        #[arg(long, default_value = ".", value_name = "DIR")]
        output_path: PathBuf,
        /// The operating system it is for, where it is not the machine's.
        #[arg(long)]
        os: Option<String>,
        /// The architecture it is for, where it is not the machine's.
        #[arg(long)]
        arch: Option<String>,
        /// Take only what the Opkgfile declares.
        #[arg(long)]
        restrict: bool,
        /// Sign it with the publisher's key, which the key store has.
        #[arg(long)]
        sign: bool,
    },
    /// Sign an archive with the publisher's key.
    Sign {
        /// The archive: an .opkg file.
        archive: PathBuf,
    },
    /// Say what an archive is.
    Info {
        /// The archive: an .opkg file.
        archive: PathBuf,
    },
    /// List what an archive has.
    Contents {
        /// The archive: an .opkg file.
        archive: PathBuf,
    },
    /// Extract an archive's files into a directory.
    Extract {
        /// The archive: an .opkg file.
        archive: PathBuf,
        /// Where the files are put.
        #[arg(long, short, default_value = ".", value_name = "DIR")]
        output: PathBuf,
    },
    /// Check that an archive is whole, and that its publisher made it.
    Validate {
        /// The archive: an .opkg file.
        archive: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum Keypair {
    /// Keep a signing key and its certificate.
    Import {
        /// The certificate: a file, or with --env the name of a variable.
        certificate: String,
        /// The key: a file, or with --env the name of a variable.
        key: String,
        /// Read them from the environment.
        #[arg(long)]
        env: bool,
        /// Take the place of a key the publisher has.
        #[arg(long)]
        replace: bool,
    },
    /// List the keys that are kept.
    List,
    /// Delete a publisher's key.
    Remove {
        /// The publisher: its domain.
        publisher: String,
    },
}

/// The commands of `ops` as its help lists them: under what each is for.
/// clap lists commands under one heading, so the list is written here, and
/// what each command is said to do is still taken from the command.
pub const GROUPS: &[(&str, &[&str])] = &[
    (
        "Manage the current tree",
        &[
            "install",
            "remove",
            "update",
            "freeze",
            "thaw",
            "plan",
            "apply",
            "transaction",
            "refresh",
            "cache",
        ],
    ),
    ("Query packages", &["list", "status", "info", "contents"]),
    ("Trees", &["tree"]),
    (
        "Repositories and publishing/fetching",
        &["repo", "publish", "yank", "channel", "fetch"],
    ),
    ("Build and sign", &["opkg", "keypair", "bootstrap"]),
    ("Other", &["version", "help"]),
];

/// `ops`, with a help that lists its commands in their groups.
pub fn command() -> clap::Command {
    use clap::CommandFactory;
    use std::fmt::Write;
    let command = Cli::command();
    let (header, literal) = {
        let styles = command.get_styles();
        (*styles.get_header(), *styles.get_literal())
    };
    let width = GROUPS
        .iter()
        .flat_map(|(_, names)| names.iter())
        .map(|name| name.len())
        .max()
        .unwrap_or(0);
    let mut listed = String::new();
    for (title, names) in GROUPS {
        let _ = writeln!(listed, "{header}{title}:{header:#}");
        for name in *names {
            let about = match command.find_subcommand(name) {
                Some(found) => found.get_about().map(|about| about.to_string()),
                // clap's own, which is not there until the command is built
                None => Some("Print this message or the help of a command".to_string()),
            };
            let pad = " ".repeat(width - name.len());
            let _ = writeln!(
                listed,
                "  {literal}{name}{literal:#}{pad}  {}",
                about.unwrap_or_default()
            );
        }
        listed.push('\n');
    }
    command.help_template(format!(
        "{{about-with-newline}}\n{{usage-heading}} {{usage}}\n\n{listed}{header}Options:{header:#}\n{{options}}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn every_command_is_in_one_group_of_the_help() {
        let grouped: Vec<&str> = GROUPS
            .iter()
            .flat_map(|(_, names)| names.iter().copied())
            .collect();
        let mut once = grouped.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), grouped.len(), "a command is in two groups");
        let command = Cli::command();
        for sub in command.get_subcommands() {
            assert!(
                grouped.contains(&sub.get_name()),
                "{} is in no group of the help: add it to GROUPS",
                sub.get_name()
            );
        }
        for name in grouped {
            assert!(
                name == "help" || command.find_subcommand(name).is_some(),
                "{name} is in the help and is no command"
            );
        }
    }
}
