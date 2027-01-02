//! What `ops` is asked: its commands and their arguments.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// The Orbital Package System.
#[derive(Debug, Parser)]
#[command(name = "ops")]
pub struct Cli {
    /// Path of the tree to operate on [default: the tree ops is installed in, or the current tree].
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        env = "OPS_TREE",
        hide_env_values = true,
        help_heading = "Global Options"
    )]
    pub tree: Option<PathBuf>,
    /// Print output as JSON and never prompt.
    #[arg(long, global = true, help_heading = "Global Options")]
    pub json: bool,
    /// Assume yes for all confirmation prompts.
    #[arg(short, long, global = true, help_heading = "Global Options")]
    pub yes: bool,
    /// Increase log verbosity (-v for info, -vv for debug).
    #[arg(short, long, global = true, action = clap::ArgAction::Count, help_heading = "Global Options")]
    pub verbose: u8,
    /// How publisher keys are checked for this run; offline uses stored keys only [default: the tree's setting].
    #[arg(
        long,
        global = true,
        value_enum,
        value_name = "MODE",
        help_heading = "Global Options"
    )]
    pub security: Option<SecurityArg>,
    #[command(subcommand)]
    pub command: Command,
    /// Whether the tree was named to the command, and not in the environment
    /// or not at all: it is then passed on as it was where ops runs again.
    #[arg(skip)]
    pub tree_was_said: bool,
    /// The values of the Treefile's properties that were given, each by its
    /// property's name: see `properties.rs`.
    #[arg(skip)]
    pub properties: std::collections::BTreeMap<String, String>,
    /// Why the Treefile cannot be used with this command, if it cannot.
    #[arg(skip)]
    pub property_conflict: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Install packages by name, from a local .opkg file, or from a URL.
    Install(Packages),
    /// Remove installed packages.
    Remove(Remove),
    /// Update the named packages, or all installed packages.
    Update(Update),
    /// Write the files that packages' templates produce.
    ///
    /// Applying a Treefile and installing packages put a package's own files in the tree.
    /// Configuring makes them ready to run: each template a package has is evaluated and
    /// what it produces is written where the package says.
    ///
    /// A template reads the tree's settings as `cfg` (see `ops cfg`), its package as `pkg`,
    /// the tree as `tree` and the machine as `sys`. It reads nothing else, so configuring
    /// needs no network and no repository.
    ///
    /// Every template is evaluated before any file is written: if one fails, nothing is
    /// written. A file a template wrote before is overwritten, even if it was edited by
    /// hand.
    ///
    /// A property the tree's Treefile marks @Runtime is an option here: run this with
    /// --help to list them. Giving one changes the tree's settings and templates, and
    /// nothing else: a property that decides which packages are installed is given to
    /// `ops apply`. The tree remembers what was given.
    Configure(Configure),
    /// Preview a change without applying it.
    Plan {
        #[command(subcommand)]
        change: Plan,
    },
    /// Install and remove packages so the tree matches a Treefile.
    ///
    /// The tree is created if it does not exist. What the Treefile says becomes the tree's
    /// intent: its repositories are set to the Treefile's, and packages are installed and
    /// removed until the tree has exactly the packages the Treefile lists, plus their
    /// dependencies.
    ///
    /// With --layer, the Treefiles are laid over the tree's intent instead, in order: what
    /// they say is added to it, and replaces what it says of the same repository or
    /// package. The tree is added to and changed, and nothing is removed.
    ///
    /// With no Treefile, the tree is made exactly what its recorded intent says. See
    /// `ops intent show`.
    ///
    /// A Treefile may declare properties, and each is an option here: run this with --help
    /// to list them. The tree remembers the values they were given, and uses them again
    /// when an option is not given. With no Treefile, giving one evaluates the Treefiles
    /// the intent is from again with that value.
    Apply {
        /// Path to a Treefile, or - to read it from standard input [default: the tree's
        /// recorded intent]. More than one may be given with --layer.
        #[arg(value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Lay the Treefiles over the tree's intent: add and replace, and remove nothing.
        #[arg(long)]
        layer: bool,
        /// Configure every package afterwards, as `ops configure` does.
        #[arg(long)]
        configure: bool,
        /// Name to register the tree under if it is created [default: default].
        #[arg(long)]
        name: Option<String>,
        /// Ignore the property values the tree remembers: properties not given use the
        /// Treefile's defaults.
        #[arg(long)]
        reset_properties: bool,
    },
    /// Download package archives to a directory without installing them.
    Fetch(Fetch),
    /// Pin installed packages at their current version.
    Freeze(Named),
    /// Unpin frozen packages so they can be updated or removed.
    Thaw(Named),
    /// List installed packages.
    List,
    /// Show the available releases of a package and which one is installed.
    Status {
        /// Package name, as name or publisher/name.
        package: String,
        /// List every build of each release, with its build time.
        #[arg(long)]
        builds: bool,
    },
    /// Show a package's details.
    Info {
        /// Package name, as name or publisher/name.
        package: String,
    },
    /// List the files an installed package owns.
    Contents {
        /// Package name, as name or publisher/name.
        package: String,
    },
    /// Refresh package metadata from the tree's repositories.
    Refresh,
    /// Show and change what the tree remembers
    ///
    /// A tree remembers values under NAMESPACE.NAME, where the namespace says what a value
    /// is for:
    ///
    ///   tree        what the tree is: os, arch, security and history
    ///   properties  the values of the tree's Treefile properties
    ///   sys         what the machine is: cores, memory, hostname, fqdn, os, arch
    ///
    /// Any other namespace is free to use, and a Treefile sets them in its `config` block.
    ///
    /// `sys` is found each time it is shown, and cannot be set. In a container it also has
    /// `cores_limit` and `memory_limit`; `cores_usable` and `memory_usable` are the lesser
    /// of what the machine has and what the container is held to.
    ///
    /// In `tree`, `security` is how publisher keys are checked when verifying packages
    /// (`default` looks up keys that have expired or are missing, `offline` uses the stored
    /// ones) and `history` is how many of the last transactions keep their removed
    /// packages in the cache. `os` and `arch` are set when the tree is created and cannot
    /// be changed.
    #[command(verbatim_doc_comment)]
    Cfg {
        #[command(subcommand)]
        command: Cfg,
    },
    /// Show or clear the tree's intent: what the Treefiles applied to it said.
    ///
    /// `ops apply` records what a Treefile says as the tree's intent, and with --layer
    /// lays it over what is recorded. `ops apply` with no Treefile makes the tree exactly
    /// what its intent says.
    Intent {
        #[command(subcommand)]
        command: Intent,
    },
    /// Manage trees (package installation roots).
    Tree {
        #[command(subcommand)]
        command: Tree,
    },
    /// Inspect, retry, and reverse transactions.
    Transaction {
        #[command(subcommand)]
        command: Transaction,
    },
    /// Manage the download cache.
    Cache {
        #[command(subcommand)]
        command: Cache,
    },
    /// Manage repositories.
    Repo {
        #[command(subcommand)]
        command: Repo,
    },
    /// Publish package archives to a repository.
    Publish(Publish),
    /// Remove a package from a repository permanently; it cannot be published again.
    Yank {
        /// Package ID, as publisher/name@version_buildtime.
        id: String,
        #[command(flatten)]
        of: OfRepository,
    },
    /// Manage the channels a published package belongs to.
    Channel {
        #[command(subcommand)]
        command: Channel,
    },
    /// Build, sign, and inspect package archives (.opkg).
    Opkg {
        #[command(subcommand)]
        command: Opkg,
    },
    /// Manage package signing keys.
    Keypair {
        #[command(subcommand)]
        command: Keypair,
    },
    /// Publish standalone binaries and their DNS signatures, for installers such as setup.sh.
    #[cfg(feature = "bootstrap")]
    Bootstrap {
        #[command(subcommand)]
        command: Bootstrap,
    },
    /// Print the ops version.
    Version,
}

#[cfg(feature = "bootstrap")]
#[derive(Debug, Subcommand)]
pub enum Bootstrap {
    /// Upload binaries and publish their signatures in DNS.
    ///
    /// Each binary is uploaded to <to>/<platform>/<name>@<version>. The platform is detected
    /// from the binary. Signatures are made with the publisher's key from the key store.
    Publish {
        /// Binaries to publish, one per platform.
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Name to publish the binaries under.
        #[arg(long)]
        name: String,
        /// Version to publish, as major.minor.patch (a leading v is allowed).
        #[arg(long, env = "VERSION", hide_env_values = true)]
        version: String,
        /// Destination to upload to: an s3://, gs://, az:// or file:// address.
        #[arg(long, value_name = "ADDRESS")]
        to: String,
        /// Public download URL [default: https://<bucket>/<path>, for a bucket named after its host].
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Keep only the newest N versions and withdraw older ones.
        #[arg(long, value_name = "COUNT")]
        keep: Option<usize>,
        /// Publisher domain [default: the publisher of the only key in the key store].
        #[arg(long)]
        publisher: Option<String>,
        /// Platform of the binary, when it cannot be detected (single binary only).
        #[arg(long, value_name = "OS-ARCH")]
        platform: Option<String>,
        /// Show what would be published without publishing.
        #[arg(long)]
        dry_run: bool,
    },
    /// List the binaries a publisher has published under a name, from DNS.
    List {
        /// Publisher domain.
        publisher: String,
        /// Name the binaries are published under.
        name: String,
    },
    /// Withdraw a version: remove its DNS signatures and, with --to, its binaries.
    Remove {
        /// Name the binaries are published under.
        #[arg(long)]
        name: String,
        /// Version to withdraw.
        #[arg(long)]
        version: String,
        /// Location of the binaries, to delete them as well.
        #[arg(long, value_name = "ADDRESS")]
        to: Option<String>,
        /// Public download URL, when it cannot be derived from --to.
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Publisher domain [default: the publisher of the only key in the key store].
        #[arg(long)]
        publisher: Option<String>,
    },
}

#[derive(Debug, Args)]
pub struct Packages {
    /// Packages to install: name or publisher/name (optionally @version), a .opkg file, or a URL.
    #[arg(required = true)]
    pub packages: Vec<String>,
    /// Refresh repository metadata first.
    #[arg(long)]
    pub refresh: bool,
}

/// Packages to install, for a preview: nothing is refreshed, since a preview changes nothing.
#[derive(Debug, Args)]
pub struct PlanInstall {
    /// Packages to install: name or publisher/name (optionally @version), a .opkg file, or a URL.
    #[arg(required = true)]
    pub packages: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Update {
    /// Packages to update, as name or publisher/name [default: all installed packages].
    pub packages: Vec<String>,
    /// Refresh repository metadata first.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Debug, Args)]
pub struct Names {
    /// Packages to update, as name or publisher/name [default: all installed packages].
    pub packages: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Configure {
    /// Packages to configure, as name or publisher/name [default: all installed packages].
    pub packages: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Named {
    /// Packages to act on, as name or publisher/name.
    #[arg(required = true)]
    pub packages: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Remove {
    /// Packages to remove, as name or publisher/name.
    #[arg(required = true)]
    pub packages: Vec<String>,
    /// Also remove packages that depend on them.
    #[arg(long)]
    pub dependents: bool,
}

#[derive(Debug, Subcommand)]
pub enum Plan {
    /// Preview an install.
    Install(PlanInstall),
    /// Preview a removal.
    Remove(Remove),
    /// Preview an update.
    Update(Names),
    /// Preview configuring: evaluate every template and list the files, writing nothing.
    Configure(Configure),
    /// Preview applying a Treefile.
    ///
    /// The Treefile's properties are options here, as for `ops apply`. Nothing is
    /// recorded or remembered by a preview.
    Apply {
        /// Path to a Treefile, or - to read it from standard input [default: the tree's
        /// recorded intent]. More than one may be given with --layer.
        #[arg(value_name = "FILE")]
        files: Vec<PathBuf>,
        /// Lay the Treefiles over the tree's intent: add and replace, and remove nothing.
        #[arg(long)]
        layer: bool,
        /// Ignore the property values the tree remembers: properties not given use the
        /// Treefile's defaults.
        #[arg(long)]
        reset_properties: bool,
    },
    /// Preview reversing a transaction.
    Reverse {
        /// Transaction ID.
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct Fetch {
    /// Packages to fetch, as name or publisher/name (optionally @version).
    #[arg(required = true)]
    pub packages: Vec<String>,
    /// Directory to save the archives in.
    #[arg(long, short, default_value = ".", value_name = "DIR")]
    pub output: PathBuf,
    /// Operating system to fetch for [default: the tree's].
    #[arg(long, value_parser = OS)]
    pub os: Option<String>,
    /// Architecture to fetch for [default: the tree's].
    #[arg(long, value_parser = ARCH)]
    pub arch: Option<String>,
    /// Refresh repository metadata first.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Debug, Subcommand)]
pub enum Intent {
    /// Print the tree's intent as one Treefile.
    ///
    /// What is printed can be applied to another tree to make it the same. It says each
    /// thing outright: the properties of the Treefiles it is from are in a comment.
    Show {
        /// List the Treefiles the intent is from instead, in the order they were applied.
        #[arg(long)]
        layers: bool,
    },
    /// Forget the tree's intent, and the property values it remembers.
    ///
    /// The tree's packages and repositories are left as they are. After this, `ops apply`
    /// needs a Treefile.
    Clear,
}

#[derive(Debug, Subcommand)]
pub enum Cfg {
    /// Show what the tree remembers: all of it, one namespace, or one value
    ///
    ///   ops cfg show
    ///   ops cfg show properties
    ///   ops cfg show properties.channel
    #[command(verbatim_doc_comment)]
    Show {
        /// What to show, as NAMESPACE or NAMESPACE.NAME [default: everything].
        #[arg(value_name = "NAMESPACE[.NAME]")]
        key: Option<String>,
    },
    /// Remember a value in the tree, under NAMESPACE.NAME
    ///
    /// In `properties` it is the value of a Treefile property: one that is set is used the
    /// next time a Treefile is applied without that option. In `tree` it changes the tree
    /// itself.
    ///
    ///   ops cfg set properties.channel beta
    ///   ops cfg set tree.security offline
    ///   ops cfg set tree.history 10
    #[command(verbatim_doc_comment)]
    Set {
        /// What to set, as NAMESPACE.NAME.
        #[arg(value_name = "NAMESPACE.NAME")]
        key: String,
        /// The value.
        value: String,
        /// What the value is [default: what it was set as before, or what it looks like].
        #[arg(long = "type", value_enum, value_name = "TYPE")]
        kind: Option<ValueType>,
    },
    /// Forget a value the tree remembers, under NAMESPACE.NAME.
    ///
    /// A Treefile property that is unset uses the Treefile's default the next time it is
    /// applied without that option. A setting of `tree` goes back to its default.
    Unset {
        /// What to forget, as NAMESPACE.NAME.
        #[arg(value_name = "NAMESPACE.NAME")]
        key: String,
    },
}

/// What a value that is set is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ValueType {
    String,
    Int,
    Float,
    Boolean,
}

/// What a tree that `ops tree init` makes is given, unless it is made empty:
/// the repository, by its short name, the channel of it the tree takes, and
/// the package that is installed, which is `ops` itself. They are what
/// `setup.sh` gives the tree it makes, and are said here and nowhere else.
pub const DEFAULT_REPOSITORY: &str = "platform.engineering/pel";
pub const DEFAULT_CHANNEL: &str = "stable";
pub const DEFAULT_PACKAGE: &str = "platform.engineering/orbital";

#[derive(Debug, Subcommand)]
pub enum Tree {
    /// Create a new tree that is ready to use, and register it.
    ///
    /// The tree is given the default repository, platform.engineering/pel on the channel
    /// stable, and the package platform.engineering/orbital, which is `ops` itself, is
    /// installed in it: the newest version the repository has for the tree's platform. The
    /// repository is added by its short name, as `ops repo add platform.engineering/pel`
    /// adds it, so it is found through its publisher's DNS records. Nothing is asked.
    ///
    /// This needs the network. If the repository cannot be found or read, or the package
    /// cannot be installed, no tree is created and nothing is registered.
    ///
    /// With --empty the tree has no repository and no package, and nothing is reached.
    ///
    /// The first tree becomes the current tree, unless it is for another platform than this
    /// machine's: make that one current with `ops tree switch`.
    Init {
        /// Name to register the tree under.
        name: String,
        /// Directory to create the tree in.
        path: PathBuf,
        /// Create the tree with no repository and no package in it. Needs no network.
        #[arg(long)]
        empty: bool,
        /// Operating system the tree's packages are for [default: this machine's].
        #[arg(long, value_parser = TREE_OS)]
        os: Option<String>,
        /// Architecture the tree's packages are for [default: this machine's].
        #[arg(long, value_parser = TREE_ARCH)]
        arch: Option<String>,
        /// Destroy any existing tree at the path and create a new one.
        #[arg(long, short)]
        force: bool,
    },
    /// Register an existing tree.
    Add {
        /// Name to register the tree under.
        name: String,
        /// Path of the tree.
        path: PathBuf,
    },
    /// List registered trees.
    List,
    /// Set the current tree.
    Switch {
        /// Tree name or path.
        name: String,
    },
    /// Unregister a tree without deleting any files.
    Forget {
        /// Registered name of the tree.
        name: String,
    },
    /// Delete a tree: its installed packages and Orbital's own data.
    Destroy {
        /// Tree name or path [default: the current tree].
        name: Option<String>,
        /// Delete the whole directory, including files Orbital did not install.
        #[arg(long)]
        purge: bool,
    },
    /// Upgrade a tree made by Orbital 0.2 to the current format, in place.
    ///
    /// The tree keeps every package it has. Its repositories are replaced by the Treefile's,
    /// since a repository of the old format is at a different address in the new one. Then
    /// its packages are updated from those repositories, and any package the Treefile lists
    /// that is missing is installed. Nothing is removed for not being listed.
    ///
    /// The Treefile is not recorded as the tree's intent, since the tree holds more than it
    /// lists: `ops apply` needs a Treefile the first time after an upgrade.
    ///
    /// Everything the update needs is downloaded and verified before the tree is changed.
    /// What the old Orbital kept is left in `.ops-v2` inside the tree; delete it once you are
    /// satisfied.
    Upgrade {
        /// Path to the Treefile, or - to read it from standard input.
        #[arg(default_value = "Treefile")]
        file: PathBuf,
        /// Name to register the tree under [default: default].
        #[arg(long)]
        name: Option<String>,
    },
    /// Check that the tree's installed files match what its packages installed.
    ///
    /// Every directory, file and symlink of each installed package is compared with the
    /// tree's record of it: that it is there, a file's size and contents, where a symlink
    /// points, and permissions. In a tree owned by root, owners are compared too.
    ///
    /// Nothing is changed. Exits with status 1 if anything differs.
    Verify {
        /// Packages to check, as name or publisher/name [default: every installed package].
        packages: Vec<String>,
    },
    /// Fix what `ops tree verify` finds.
    ///
    /// Permissions, owners and symlinks are corrected in place, and missing directories are
    /// created. A file that is missing or whose contents changed is extracted again from its
    /// package, which is downloaded and verified first if it is not in the cache.
    ///
    /// Only the affected files are written. A file cannot be restored if its package is no
    /// longer in the cache or any repository: update or reinstall that package instead.
    ///
    /// Exits with status 1 if anything could not be repaired; each is listed with the reason.
    Repair {
        /// Packages to repair, as name or publisher/name [default: every installed package].
        packages: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SecurityArg {
    Default,
    Offline,
}

#[derive(Debug, Subcommand)]
pub enum Transaction {
    /// List transactions, oldest first.
    List,
    /// Show the details of a transaction.
    Show {
        /// Transaction ID.
        id: String,
    },
    /// Resume an unfinished transaction.
    Retry {
        /// Transaction ID [default: the unfinished transaction].
        id: Option<String>,
    },
    /// Close an unfinished transaction, leaving the tree as it is.
    Abandon {
        /// Transaction ID [default: the unfinished transaction].
        id: Option<String>,
    },
    /// Reverse a completed transaction.
    Reverse {
        /// Transaction ID.
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum Cache {
    /// Delete cached files that are no longer needed.
    Clean,
    /// Delete everything in the cache.
    Clear,
}

/// Which repository of the tree's.
#[derive(Debug, Args)]
pub struct OfRepository {
    /// Repository, as publisher/name [default: the tree's only repository].
    #[arg(long, value_name = "PUBLISHER/NAME")]
    pub repo: Option<String>,
    /// Platforms to act on [default: every platform]. May be given more than once.
    #[arg(long, value_name = "OS-ARCH")]
    pub platform: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum Repo {
    /// Add a repository to the tree.
    Add {
        /// Repository: its short name, publisher/name, which is looked up in the publisher's
        /// DNS records now and each time the repository is used, so that the tree follows
        /// it if it moves; or its address, a file://, https://, s3://, gs:// or az:// URI
        /// ending in publisher/name, which is used as given.
        address: String,
        /// Channels to install from.
        #[arg(long, short, required = true)]
        channel: Vec<String>,
        /// Address to publish to, when different from the address it is read from.
        #[arg(long)]
        publish: Option<String>,
        /// Priority among the tree's repositories; lower numbers are preferred.
        #[arg(long, default_value_t = 0)]
        priority: u32,
        /// Number of versions of each package to keep in each channel; older ones are
        /// removed when publishing and by `ops repo clean` (0 keeps all).
        #[arg(long, value_name = "COUNT", default_value_t = 0)]
        keep: u32,
    },
    /// Remove a repository from the tree.
    Remove {
        /// Repository, as publisher/name.
        #[arg(value_name = "PUBLISHER/NAME")]
        name: String,
    },
    /// List the tree's repositories.
    List,
    /// List the packages in a repository.
    Contents {
        /// Repository, as publisher/name [default: the tree's only repository].
        #[arg(value_name = "PUBLISHER/NAME")]
        name: Option<String>,
        /// Show every platform and channel, read live from the repository.
        #[arg(long)]
        all: bool,
    },
    /// Create a new, empty repository
    ///
    /// Give an address to create one anywhere, without needing a tree:
    ///
    ///   ops repo init s3://bucket/path/publisher/name
    ///   ops repo init gs://bucket/path/publisher/name
    ///   ops repo init az://account/container/path/publisher/name
    ///   ops repo init file:///srv/repos/publisher/name
    ///
    /// or give the name of one of the tree's repositories to create it at that repository's
    /// publish address.
    ///
    /// A repository that already exists is left alone unless --force is given, which deletes
    /// everything in it and leaves it empty.
    #[command(verbatim_doc_comment)]
    Init {
        /// Address to create the repository at (s3://, gs://, az:// or file://, ending in publisher/name),
        /// or one of the tree's repositories as publisher/name [default: the tree's only repository].
        #[arg(value_name = "ADDRESS | PUBLISHER/NAME")]
        name: Option<String>,
        /// If the repository already exists, delete everything in it.
        #[arg(short, long)]
        force: bool,
    },
    /// Remove old package versions and delete archives that are no longer needed.
    ///
    /// Keeps the newest versions of each package in each channel, as many as the repository's
    /// keep setting or --keep, and removes the rest from the index. Then deletes stored
    /// archives that the index does not list. An unlisted archive less than a day old is left
    /// alone, since it may belong to a publish that is still running.
    Clean {
        #[command(flatten)]
        of: OfRepository,
        /// Number of versions of each package to keep (0 keeps all) [default: the repository's
        /// keep setting].
        #[arg(long, value_name = "COUNT")]
        keep: Option<u32>,
    },
    /// Verify that a repository's index matches its stored archives.
    Verify(OfRepository),
    /// Remove index entries whose archives are missing or the wrong size.
    ///
    /// Archives the index does not list are not added back: `ops repo clean` deletes them.
    Repair(OfRepository),
    /// Change the settings of one of the tree's repositories.
    ///
    /// Only the settings that are given change.
    Set {
        /// Repository, as publisher/name [default: the tree's only repository].
        #[arg(value_name = "PUBLISHER/NAME")]
        name: Option<String>,
        /// Channels to install from, replacing the current ones.
        #[arg(long, short)]
        channel: Vec<String>,
        /// Address to publish to.
        #[arg(long, value_name = "ADDRESS", conflicts_with = "no_publish")]
        publish: Option<String>,
        /// Publish to the address the repository is read from.
        #[arg(long)]
        no_publish: bool,
        /// Priority among the tree's repositories; lower numbers are preferred.
        #[arg(long)]
        priority: Option<u32>,
        /// Number of versions of each package to keep in each channel (0 keeps all).
        #[arg(long, value_name = "COUNT")]
        keep: Option<u32>,
        /// Use the repository again.
        #[arg(long, conflicts_with = "disable")]
        enable: bool,
        /// Stop using the repository without removing it.
        #[arg(long)]
        disable: bool,
    },
}

#[derive(Debug, Args)]
pub struct Publish {
    /// Archives (.opkg files) to publish.
    #[arg(required = true)]
    pub archives: Vec<PathBuf>,
    /// Channels to publish to.
    #[arg(long, short, required = true)]
    pub channel: Vec<String>,
    /// Repository, as publisher/name [default: the tree's only repository].
    #[arg(long, value_name = "PUBLISHER/NAME")]
    pub repo: Option<String>,
    /// Number of versions of each package to keep in each channel after publishing (0 keeps
    /// all) [default: the repository's keep setting].
    #[arg(long, value_name = "COUNT")]
    pub keep: Option<u32>,
}

#[derive(Debug, Subcommand)]
pub enum Channel {
    /// Add a published package to a channel.
    Add {
        /// Package ID, as publisher/name@version_buildtime.
        id: String,
        /// Channel name.
        channel: String,
        #[command(flatten)]
        of: OfRepository,
    },
    /// Remove a package from a channel. Removing it from its last channel unpublishes it.
    Remove {
        /// Package ID, as publisher/name@version_buildtime.
        id: String,
        /// Channel name.
        channel: String,
        #[command(flatten)]
        of: OfRepository,
    },
}

#[derive(Debug, Subcommand)]
pub enum Opkg {
    /// Build a package archive from an Opkgfile.
    ///
    /// The package contents are taken from `dist/` next to the Opkgfile, laid out as
    /// they will be installed: `dist/bin/tool` becomes `bin/tool` in the tree.
    /// Use --target-path to take them from another directory.
    Build {
        /// Path to the Opkgfile.
        #[arg(default_value = "Opkgfile")]
        file: PathBuf,
        /// Directory holding the package contents [default: dist/ next to the Opkgfile].
        #[arg(long, value_name = "DIR")]
        target_path: Option<PathBuf>,
        /// Directory to write the archive to.
        #[arg(
            long = "output",
            short,
            alias = "output-path",
            default_value = ".",
            value_name = "DIR"
        )]
        output_path: PathBuf,
        /// Operating system the package is for [default: this machine's].
        #[arg(long, value_parser = OS)]
        os: Option<String>,
        /// Architecture the package is for [default: this machine's].
        #[arg(long, value_parser = ARCH)]
        arch: Option<String>,
        /// Package only the files the Opkgfile declares, ignoring anything else in the directory.
        #[arg(long)]
        restrict: bool,
        /// Sign the archive with the publisher's key from the key store.
        #[arg(long)]
        sign: bool,
    },
    /// Sign an archive with the publisher's key.
    Sign {
        /// Path to the .opkg archive.
        archive: PathBuf,
    },
    /// Show an archive's package details.
    Info {
        /// Path to the .opkg archive.
        archive: PathBuf,
    },
    /// List the files in an archive.
    Contents {
        /// Path to the .opkg archive.
        archive: PathBuf,
    },
    /// Print an archive's manifest as JSON.
    ///
    /// The manifest is the header, every directory, file and link with its owner, mode,
    /// digest and place in the archive, and the signatures.
    Dump {
        /// Path to the .opkg archive.
        archive: PathBuf,
    },
    /// Extract an archive's files to a directory.
    Extract {
        /// Path to the .opkg archive.
        archive: PathBuf,
        /// Directory to extract into.
        #[arg(long, short, default_value = ".", value_name = "DIR")]
        output: PathBuf,
    },
    /// Verify an archive's integrity and its publisher's signature.
    Verify {
        /// Path to the .opkg archive.
        archive: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum Keypair {
    /// Import a signing key and its certificate into the key store.
    Import {
        /// Certificate file, or with --env the name of an environment variable holding it.
        certificate: String,
        /// Private key file, or with --env the name of an environment variable holding it.
        key: String,
        /// Read the certificate and key from environment variables.
        #[arg(long)]
        env: bool,
        /// Replace the publisher's existing key.
        #[arg(long)]
        replace: bool,
    },
    /// List the signing keys in the key store.
    List,
    /// Delete a publisher's signing key from the key store.
    Remove {
        /// Publisher domain.
        publisher: String,
    },
}

/// How `ops` ends, as its help says it: each status, and what it says.
const EXIT_STATUS: &[(&str, &str)] = &[
    ("0", "the command succeeded"),
    ("1", "the command failed"),
    (
        "2",
        "a confirmation prompt was declined, or the command line was not valid",
    ),
];

// What an operating system and an architecture may be: a tree is of one, and
// a package may also be for all.
const OS: [&str; 3] = ["linux", "darwin", "all"];
const ARCH: [&str; 3] = ["x8664", "arm64", "all"];
const TREE_OS: [&str; 2] = ["linux", "darwin"];
const TREE_ARCH: [&str; 2] = ["x8664", "arm64"];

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
            "configure",
            "transaction",
            "refresh",
            "cache",
            "cfg",
            "intent",
        ],
    ),
    ("Query packages", &["list", "status", "info", "contents"]),
    ("Trees", &["tree"]),
    (
        "Repositories, publishing and fetching",
        &["repo", "publish", "yank", "channel", "fetch"],
    ),
    (
        "Build and sign",
        &[
            "opkg",
            "keypair",
            #[cfg(feature = "bootstrap")]
            "bootstrap",
        ],
    ),
    ("Other", &["version", "help"]),
];

/// What the help of `ops` itself has that the help of its commands does
/// not: its commands in their groups, and how it ends.
pub const HELP: crate::help::Root<'static> = crate::help::Root {
    groups: GROUPS,
    closing: &[("Exit status", EXIT_STATUS)],
};

/// How what clap says itself is styled: an error of the command line, the
/// usage under it, and where to look for more. Help is not clap's: it is
/// rendered in `help.rs`, and this agrees with it. What is typed as it is, a
/// command or an option, is bold, as a name is; what stands for something to
/// be given is faint, and so is a heading; `error:` is red and bold, as a
/// failure is; what was typed and is not known is yellow, and what may have
/// been meant is green. Nothing is said by color alone, and with `NO_COLOR`
/// set there is none.
fn theme() -> clap::builder::Styles {
    use clap::builder::styling::{AnsiColor, Style};
    clap::builder::Styles::styled()
        .header(Style::new().dimmed())
        .usage(Style::new().dimmed())
        .literal(Style::new().bold())
        .placeholder(Style::new().dimmed())
        .error(AnsiColor::Red.on_default().bold())
        .valid(AnsiColor::Green.on_default())
        .invalid(AnsiColor::Yellow.on_default())
}

/// `ops`, as clap has it from what is declared here. Its help is given to
/// it once it is whole: see [`crate::help::given`].
pub fn command() -> clap::Command {
    use clap::CommandFactory;
    Cli::command().styles(theme())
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

    /// The help of `tree init` is written out, and names what the tree is
    /// given: it is held to what is given.
    #[test]
    fn the_help_of_tree_init_names_what_a_tree_is_given() {
        let command = Cli::command();
        let init = command
            .find_subcommand("tree")
            .and_then(|tree| tree.find_subcommand("init"))
            .unwrap();
        let help = init.get_long_about().unwrap().to_string();
        for named in [DEFAULT_REPOSITORY, DEFAULT_CHANNEL, DEFAULT_PACKAGE] {
            assert!(help.contains(named), "{named} is not in:\n{help}");
        }
    }
}
