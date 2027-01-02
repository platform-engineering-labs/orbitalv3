# Roadmap

Where Orbital is going. This is a list of what is intended, not a schedule: nothing here has a
date, and the order within a section is not a promise. What has been decided and built is in
[Design.md](Design.md) and the [changelog](Changelog.md); the working notes are in
[docs/Plan.md](docs/Plan.md).

## Goals

1. **Take the place of Homebrew on Linux and macOS, and be exactly the same on each.** The same
   commands, the same packages by the same names, and the same files to say what a machine has,
   whichever of the two it is.
2. **Be a system's package manager, and what a distribution is built on.** Not a tool beside the
   system's own, as it is today, but able to be the system's own: everything a system package
   has to say, and everything `apt`, `dnf` or `pacman` does on a machine.
3. **Be a composition layer for containers.** You describe what goes into a container, its
   packages and how they are configured, and Orbital builds the image from that description,
   with no Dockerfile. The same description should also make containers easier to run: settings
   given when one starts, every package in it signed and checkable, and images that share the
   layers they have in common.
4. **Be a one-stop toolkit for delivering software, for systems and for programs.** One set of
   tools takes software from a build to wherever it runs: packaging it, signing it, publishing
   it, installing it on a machine, and putting it in a container. A person uses it through
   `ops`, and a program uses it through the libraries, so that a product can ship and update
   itself with the same tools that ship a whole system.

One rule holds across all four: **a package says what it needs, and brings no script to run.**
Everything a package does to a machine is an action, which Orbital carries out, can show before
it does it, can verify afterwards and can undo. So much of what follows is new actions, where
another package manager would leave it to a script in the package.

Each item below says where it stands: **not built**, **partly** (with what is there), or
**open** (not yet decided how, or whether).

## 1. In the place of Homebrew, the same on Linux and macOS

Orbital runs on Linux (x86-64 and ARM) and on macOS (Apple silicon), and a tree is made and used
the same way on each.

- **One way on both.** Partly: `ops` has the same commands and the same output on each, a
  package has one name with a build for each platform, and a Treefile says a tree for either.
  Open: what differs beneath, such as where a tree is by default and how `ops` becomes root, is
  the same today and has to stay so as what is below is added.
- **Enough packages.** Partly: the publisher's own tools, and a handful in
  [opkg-contrib](https://github.com/platform-engineering-labs/opkg-contrib). Not built: the
  thousands that make it a replacement, which is the building at scale under the second goal.
- **Finding a package.** Not built: searching by name or by what a package says of itself.
  `ops status` and `ops info` say what there is of one that is named.
- **Without root.** Partly: a tree can be anywhere and belongs to whoever makes it, so one in a
  home directory needs no root. The tree the setup script makes where nothing else is said, `/opt/pel`, is root's.
- **A file that says what a machine has.** Partly: a Treefile, which is to a tree what a
  Brewfile is and more, since it also says how packages are configured. Treefiles are
  [unstable](README.md#stability) while the third goal is worked on.
- **Applications.** Open: programs with a window, which on macOS are bundles in `/Applications`
  and are installed another way than a command is.
- **Services a person runs.** Not built: starting a database at login and stopping it. It is
  the service action of the second goal, for a user and not the system.
- **Cleaning up.** Partly: `ops cache` manages what was downloaded. Not built: removing what
  was brought in by something that is gone, for a tree with no Treefile.
- **Completion in a shell.** Not built.

## 2. A system's package manager, and what a distribution is built on

Today Orbital installs into a tree beside the system: `/opt/pel`, or a directory of your own.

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

### What a distribution is built on

A distribution is built on a package manager only when there are packages for a whole system.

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

## 3. A composition layer for containers

**This is what is being worked on now.** A Treefile already describes a set of packages and how
they are configured. The aim is to build a container image from that same Treefile, without a
Dockerfile, a container runtime or root, and to publish it to a bucket that container tools pull
from directly. The image side is
[ooci](https://github.com/platform-engineering-labs/ooci); Orbital applies the Treefile and hands
ooci the files.

- **An image from a Treefile.** Not built. Open: whether the tree in an image sits under a prefix
  or at `/`, and one layer for each package so that images share what they have in common.
- **Configuring at start.** Partly: a tree is configured from its templates, and a Treefile's
  `@Runtime` properties can be given then. Not built: a command that configures and then runs the
  container's program.
- **Users in an image.** Open: how users other than root are said, and how they are merged into a
  base image's `/etc/passwd` and `/etc/group`. See "Users and groups" under the second goal,
  which is the same question for a machine.

Treefiles and everything built on them are unstable while this is done: see
[Stability](README.md#stability).

## 4. A one-stop toolkit for delivering software

Most of the pieces exist, each as a tool or a library of its own. What is wanted is that they
work as one, and that nothing a delivery needs is missing from them.

- **From a build to a package.** Built: `ops opkg build` makes a package from a directory and
  an Opkgfile, and signs it. Not built: building from source, which is under the second goal.
- **Publishing.** Built: a repository in a bucket, behind any server or in a directory, with
  channels, and a publisher's keys and repositories found through its DNS.
- **Installing, on a machine and in CI.** Built: `ops`, the setup script, and the
  [setup-orbital](https://github.com/platform-engineering-labs/setup-orbital) action.
- **Containers.** Partly: [ooci](https://github.com/platform-engineering-labs/ooci) builds,
  publishes, signs and verifies images. Not built: Orbital building one from a Treefile, which
  is the third goal.
- **Programs that deliver themselves.** Partly: a program can use the libraries to install and
  update packages, its own among them, without running `ops`. Not built: a ready-made way for a
  program to update itself, and to say so to the person using it.
- **One set of tools.** Partly: packages, keys, stores and images are each a library, in Rust
  and in Go, that the others are built on. Open: how much of what is separate today, such as
  publishing keys to DNS, is done through `ops`.
- **What is delivered, and to where.** Not built: saying which version is on which machines,
  and moving a release from one channel to the next as it proves itself.

## The library in other languages

Orbital is a library first, and `ops` is a program that uses it. A program in another language
should be able to do what `ops` does without running `ops`: install packages, make and change
trees, read repositories, and verify what it is given.

- **Rust.** Built: this repository, which holds the rules and the test vectors that every
  implementation is held to.
- **Go.** Built: [orbital-go](https://github.com/platform-engineering-labs/orbital-go), which
  follows the Rust library release for release.
- **Swift.** Not built. Wanted: the library for Swift, so that an application for macOS or iOS
  can use Orbital directly. Open: whether it is a third implementation held to the same vectors,
  as Go's is, or Swift over the Rust library.

## Security

Orbital's trust is [opki](https://github.com/platform-engineering-labs/opki)'s: a publisher's
keys are certificates in its DNS, which DNSSEC protects, and every package is signed with one of
them. So what follows is opki's to build, and Orbital's to take up.

- **Readiness for quantum computers.** Not built. Everything that signs today is classical:
  Ed25519, ECDSA and RSA in opki, and DNSSEC beneath them. What is hashed is not at risk in the
  same way: a package's files, and what is signed, are SHA-512.
  - Wanted: publisher certificates and package signatures in a post-quantum algorithm (ML-DSA).
    opki is made so that this is an addition and not a redesign: a signature names its
    algorithm, a certificate's record may be in several parts, as one of that size has to be,
    and a domain may have a post-quantum hierarchy beside its classical one and retire the
    classical one by deleting its records.
  - Open: when. Keys are found through DNS, so post-quantum certificates do not change what a
    tree can rely on until DNSSEC is post-quantum too, and that is not yet a standard. A package
    signed today stays verifiable only for as long as the classical signature on it can be
    trusted, so the packages that are already published are part of the question.
- **Key distribution on a blockchain.** Open, and to be explored: publishing and looking up a
  publisher's certificates on a blockchain, as a way to find keys beside DNS. It would not take
  the place of DNS. Which network is not decided, and nothing is built. What a certificate is,
  how a key is named, what a signature is and how one is verified would stay as they are: only
  where certificates are published and found would be added to.
- **Where signing keys are kept.** Partly: a signing key is in a file that only its owner can
  read. Not built: keeping it encrypted, or in the machine's keychain or a hardware key.
