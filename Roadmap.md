# Roadmap

Where Orbital is going. This is a list of what is intended, not a schedule: nothing here has a
date, and the order within a section is not a promise. What has been decided and built is in
[Design.md](Design.md) and the [changelog](Changelog.md); the working notes are in
[docs/Plan.md](docs/Plan.md).

Each item says where it stands: **not built**, **partly** (with what is there), or **open** (not
yet decided how, or whether).

## Now: container images

Building an OCI image from a Treefile, with no container runtime and no root, and publishing it
to a bucket that container tools pull from directly. The image side is
[ooci](https://github.com/platform-engineering-labs/ooci); Orbital applies the Treefile and hands
ooci the files.

- **An image from a Treefile.** Not built. Open: whether the tree in an image sits under a prefix
  or at `/`, and one layer for each package so that images share what they have in common.
- **Configuring at start.** Partly: a tree is configured from its templates, and a Treefile's
  `@Runtime` properties can be given then. Not built: a command that configures and then runs the
  container's program.
- **Users in an image.** Open: how users other than root are said, and how they are merged into a
  base image's `/etc/passwd` and `/etc/group`. See "Users and groups" below, which is the same
  question for a machine.

Treefiles and everything built on them are unstable while this is done: see
[Stability](README.md#stability).

## Replacing a system package manager

Today Orbital installs into a tree beside the system: `/opt/pel`, or a directory of your own. The
aim is for it to be able to be the package manager of the system itself, which means a package
has to be able to say everything a system package says, and `ops` has to do on a machine what
`apt`, `dnf` or `pacman` does.

One rule shapes all of it: **a package says what it needs, and brings no script to run.**
Everything a package does to a machine is an action, which Orbital carries out, can show before
it does it, can verify afterwards and can undo. So most of what follows is new actions, where
another package manager would leave it to a script in the package.

### What a package can say

- **Users and groups.** Not built. A package that needs a user can only name one that is already
  there (`no-such-owner` otherwise). Wanted: an action that says a system user or group, how its
  id is chosen, and what happens to it when the package is removed.
- **Services.** Not built. Wanted: an action that says a service, which Orbital enables, starts,
  restarts when the package is updated and stops when it is removed, through systemd on Linux and
  launchd on macOS, and not at all in a container image.
- **Extended attributes.** Not built. File capabilities (so that a program can bind a low port
  without being set-user-id), access control lists, and SELinux labels.
- **More kinds of file.** Not built: hard links, device nodes and named pipes. A package has
  directories, files and symbolic links, and a build refuses anything else.
- **Configuration.** Orbital does not do what other package managers do here, and will not: a
  package does not ship a configuration file for an administrator to edit, and there is no
  merging of what was edited with what the next version ships. Configuration is written from a
  package's templates and what the tree is told, so it is made again the same way on every
  machine and after every update, and nothing is edited in place. Partly built: templates, what a
  tree is told, and configuring. Wanted: a package saying what it can be told and what each
  setting is where nothing is said, so that its defaults are in one place and a value of the
  wrong kind is refused when it is given.
- **What must be rebuilt when packages change.** Not built. The shared library cache, font and
  icon caches, the certificate bundle, the manual page index, kernel module dependencies, the
  initial ramdisk. Other package managers call these triggers and run scripts for them. Open: how
  a package says one without bringing a script.
- **Choosing between providers.** Partly: a package can provide a name that several packages
  can each be, so that what depends on `editor` is met by any of them, and a package that also
  conflicts with the name it provides keeps the others out, so that a tree has one. Not built:
  several of them in a tree at once with one chosen to have the name they share, as two Java
  runtimes with one of them as `java`; and saying which provider is preferred, where today it is
  the first by name. Open: a name that packages of more than one publisher can provide. A
  package provides only names of its own publisher, since a publisher speaks for its own names
  and nobody else's.
- **Replaces.** Not built: a package that takes the place of another that was renamed or split.
  A package can depend on, conflict with and provide a name.
- **Optional dependencies.** Not built: what a package works better with and does not need.

### What `ops` does on a machine

- **A tree at `/`.** Open. A tree is its own directory. At `/` it shares the filesystem with
  files no package owns, and with directories that are symbolic links (`/lib` to `/usr/lib`).
- **Starting a system from nothing.** Not built: making a root filesystem from packages alone.
  It is nearly the same work as an image from a Treefile.
- **The kernel, the boot loader and the initial ramdisk.** Not built, and it depends on the
  rebuilding above.
- **Restarting what an update affects.** Not built: services that are running a library that was
  replaced, and saying that the machine needs a reboot.
- **Removing what is no longer needed.** Partly: a tree records which packages were asked for
  and which were brought in by something that needs them, and `ops apply` removes what a
  Treefile does not ask for and nothing needs. Not built: a command that does the same for a
  tree that has no Treefile. `ops remove` takes out what is named, and with `--dependents` what
  depends on it, and leaves what it had brought in.
- **Which package owns a file, and searching.** Partly: `ops contents` lists what a package
  owns, and `ops status` and `ops info` say what there is of a package that is named. Not built:
  asking which package owns a path, and searching packages by what they say of themselves.
- **Undoing.** Partly: every change is a transaction, which `ops transaction reverse` undoes. Not built: working
  with filesystem snapshots, so that a failed update of a running system is undone as a whole.
- **Updating unattended.** Not built: on a timer, security fixes only, with a report.
- **Becoming root.** Partly: `ops` runs itself again under `sudo` for a tree that root owns.
  Not built: `doas`, `run0`.
- **Private repositories.** Partly: a bucket is read and written with the credentials the
  machine has. Not built: credentials that Orbital keeps, a way to give one for a repository
  behind HTTPS, and the repository server.

### What a distribution needs

A package manager replaces the system's only when there are packages for a whole system.

- **Building at scale.** Partly: a package is built from a directory and an Opkgfile, and
  [opkg-contrib](https://github.com/platform-engineering-labs/opkg-contrib) builds a handful.
  Not built: recipes that build from source, a build farm, finding a package's dependencies from
  the libraries it links, debugging symbols apart from the program, and one source making several
  packages.
- **Security advisories.** Not built: saying which versions a vulnerability affects, and which
  installed packages that is.
- **Distribution.** Partly: a repository is files in a bucket or behind any server, with
  channels. Not built: mirrors, and sending only what changed between two versions.
- **Provenance.** Partly: every package is signed by its publisher, whose keys are in DNS. Not
  built: saying what a package was built from, and a list of what is in it.

## Also wanted

- **Where keys are kept.** Signing keys are in a file that is not encrypted.
