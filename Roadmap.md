# Roadmap

Where Orbital is heading. This is a statement of direction, not a schedule: nothing here has a
date, and the order within a section isn't a priority list. What is already decided and built
is documented in [Design.md](Design.md) and the [changelog](Changelog.md); working notes live
in [docs/Plan.md](docs/Plan.md).

## Goals

1. **Replace Homebrew on Linux and macOS with the exact same experience on both.** Same
   commands, same package names, and the same files to describe a machine, regardless of OS.
2. **Work as a full system package manager and the foundation of a distribution.** Not just a
   tool living alongside the system package manager as it does today, but capable of being the
   system's own: covering everything a system package needs to declare and everything `apt`,
   `dnf`, or `pacman` handles on a machine.
3. **Act as a composition layer for containers.** Describe what goes into a container (its
   packages and configuration) and let Orbital build the image directly with no Dockerfile. The
   same description should make containers easier to run: runtime settings passed at startup,
   every package signed and verifiable, and shared layers across images.
4. **Be a one-stop toolkit for software delivery, for both systems and applications.** One set
   of tools takes software from build to wherever it runs: packaging, signing, publishing,
   installing on a machine, and assembling container images. People use it through `ops`, and
   applications embed it through the libraries, so a product can ship and update itself with
   the same tooling that ships an entire system.

One principle holds across all four goals: **packages declare what they need instead of
shipping scripts to run.** Everything a package does to a machine is a declared action that
Orbital executes, can preview beforehand, can verify afterward, and can undo. As a result, much
of the work below involves adding new action types where other package managers would punt to a
maintainer script.

Each item below notes its current status: **built**, **partly** (with what already exists),
**not built**, or **open** (the design or whether to build it isn't settled yet).

## 1. Replacing Homebrew on Linux and macOS

Orbital runs on Linux (x86-64 and ARM64) and macOS (Apple silicon), and trees are created and
managed the same way on both.

- **Consistent experience across platforms.** Partly: `ops` has the same commands and output on
  both OSes, packages share one name with builds per platform, and a Treefile describes a tree
  for either. Open: keeping platform differences (like default tree locations and privilege
  escalation) from diverging as OS-specific features like GUI apps and user services are added.
- **Package catalog.** Partly: our own tools plus a handful of packages in
  [opkg-contrib](https://github.com/platform-engineering-labs/opkg-contrib). Not built: the
  thousands of packages needed to genuinely replace Homebrew, which depends on building at
  scale under goal 2.
- **Searching for packages.** Not built: searching by name or description. Today, `ops status`
  and `ops info` only work when you already know a package's name.
- **Rootless operation.** Partly: a tree can live anywhere and is owned by whoever creates it,
  so a tree in a home directory needs no root. The default tree created by the setup script,
  `/opt/pel`, is owned by root.
- **Declarative machine configuration.** Partly: a Treefile covers what a Brewfile does and
  more, since it also declares package configuration. Treefiles remain
  [unstable](README.md#stability) while goal 3 is in progress.
- **GUI applications.** Open: desktop apps, such as `.app` bundles in `/Applications` on macOS,
  which aren't installed the same way CLI tools are.
- **User services.** Not built: starting and stopping user-level background services (like a
  local database) at login. This is the user-scoped version of the service action under goal 2.
- **Cleanup and orphan removal.** Partly: `ops cache` manages downloaded archives. Not built:
  removing orphaned dependencies in trees that don't use a Treefile (see "Removing unused
  dependencies" under goal 2).
- **Shell completion.** Not built.

## 2. A system package manager and distribution foundation

Today Orbital installs into a self-contained tree alongside the host OS (`/opt/pel`, or any
directory you choose).

### What a package can declare

- **Users and groups.** Not built. Today a package can only reference an existing owner
  (otherwise installation fails with `no-such-owner`). Wanted: an action to declare a system
  user or group, how its UID/GID is allocated, and what happens to it when the package is
  removed.
- **Services.** Not built. Wanted: an action to declare a service that Orbital enables, starts,
  restarts on upgrade, and stops on removal (via systemd on Linux, launchd on macOS, and as a
  no-op inside container images).
- **Extended attributes.** Not built. File capabilities (so a binary can bind a low port
  without setuid), ACLs, and SELinux labels.
- **Additional file types.** Not built: hard links, device nodes, and named pipes. Today
  packages support directories, regular files, and symlinks; builds reject anything else.
- **Configuration.** Orbital intentionally breaks from traditional package managers here:
  packages don't ship hand-edited config files, and there is no three-way merging of local
  edits on upgrade. Configuration is rendered from package templates and tree settings, so it
  reproduces identically on every machine and across every update. Partly: templates, tree
  settings, and `ops configure`. Wanted: a way for packages to declare their supported
  settings, types, and defaults in one place so invalid values are caught up front.
- **Post-change rebuilds (triggers).** Not built. Rebuilding the shared library cache, font and
  icon caches, CA certificate bundle, man page index, kernel module dependencies, and initramfs.
  Other package managers handle these with trigger scripts. Open: how packages declare them
  without shipping scripts.
- **Choosing between providers.** Partly: multiple packages can provide the same virtual name
  (such as `editor`), satisfying anything that depends on it, and a package can conflict with
  that name so only one provider is installed at a time. Not built: installing multiple
  providers side by side and selecting a default (like two Java runtimes with one mapped to
  `java`), or expressing provider preference (today the first by name wins). Open:
  cross-publisher virtual names. Today a package can only provide names under its own
  publisher, since each publisher is authoritative only for its own namespace.
- **Replaces.** Not built: declaring that a package supersedes another that was renamed or
  split. Today packages support dependencies, conflicts, and provides.
- **Optional dependencies.** Not built: recommending packages that add functionality without
  being strictly required.

### What `ops` does on a machine

- **A tree at `/`.** Open. Today a tree owns its entire directory. At `/`, it has to coexist
  with unmanaged system files and symlinked top-level directories (like `/lib -> /usr/lib`).
- **Bootstrapping a system from scratch.** Not built: assembling a complete root filesystem
  solely from packages. This overlaps closely with building container images from a Treefile.
- **Kernel, bootloader, and initramfs.** Not built; depends on the trigger/rebuild mechanism
  above.
- **Restarting affected services.** Not built: detecting running services still holding
  replaced shared libraries, and flagging when a reboot is required.
- **Removing unused dependencies.** Partly: trees track explicitly requested packages
  separately from transitive dependencies, and `ops apply` prunes anything a Treefile no longer
  needs. Not built: an equivalent prune command for trees without a Treefile (`ops remove`
  removes the named package, and optionally `--dependents`, but leaves unused dependencies
  behind).
- **File ownership queries and package search.** Partly: `ops contents` lists the files a
  package owns, and `ops status`/`ops info` inspect a named package. Not built: reverse lookup
  (asking which package owns a given path) and searching across packages.
- **Rollback.** Partly: every change is recorded as a transaction that `ops transaction reverse`
  can undo. Not built: filesystem snapshot integration so a failed live-system upgrade rolls
  back atomically.
- **Unattended updates.** Not built: scheduled, security-only updates with reporting.
- **Privilege escalation.** Partly: `ops` re-executes itself under `sudo` for root-owned trees.
  Not built: `doas` and `run0`.
- **Private repositories.** Partly: cloud buckets work with ambient machine credentials. Not
  built: a credential store managed by Orbital, authentication for HTTPS repositories, and the
  dedicated repository server.

### What a distribution is built on

A package manager only becomes the basis of a distribution once it can produce and maintain
packages for an entire system.

- **Building at scale.** Partly: `ops opkg build` packages a directory using an Opkgfile, and
  [opkg-contrib](https://github.com/platform-engineering-labs/opkg-contrib) maintains a small
  set of packages. Not built: source build recipes, a build farm, automatic shared-library
  dependency detection, split debug symbols, and building multiple packages from one source.
- **Security advisories.** Not built: mapping vulnerabilities to affected package versions and
  flagging affected installations.
- **Distribution and mirrors.** Partly: repositories are static files in a bucket or behind any
  web server, organized by channel. Not built: repository mirroring and delta updates between
  versions.
- **Provenance.** Partly: every package is signed by its publisher, whose keys live in DNS. Not
  built: build provenance metadata and SBOM generation.

## 3. A composition layer for containers

**This is the current focus.** A Treefile already describes a set of packages and how they are
configured. The goal is to build a container image directly from that same Treefile, with no
Dockerfile, no container runtime, and no root, and publish it to a bucket that standard
container tools can pull from directly. The OCI image layer is handled by
[ooci](https://github.com/platform-engineering-labs/ooci); Orbital applies the Treefile and
hands `ooci` the resulting files.

- **Building an image from a Treefile.** Not built. Open: whether the Orbital tree inside a
  container lives under a prefix (like `/opt/pel`) or at `/`, and emitting one layer per
  package so images share common layers.
- **Startup configuration.** Partly: trees can be configured from templates, and `@Runtime`
  Treefile properties can be passed at configure time. Not built: an entrypoint command that
  configures the tree and execs the container's target program.
- **Users in an image.** Open: how non-root users are declared and merged into a base image's
  `/etc/passwd` and `/etc/group`. This ties directly into "Users and groups" under goal 2.

Treefiles and the features built on them remain unstable while this work is underway; see
[Stability](README.md#stability).

## 4. A one-stop toolkit for delivering software

Most of the individual pieces already exist as standalone tools or libraries. The goal here is
to make them work smoothly together and fill in the remaining gaps in the delivery lifecycle.

- **From build to package.** Built: `ops opkg build` creates and signs a package from a
  directory and an Opkgfile. Not built: building from source (covered under goal 2).
- **Publishing.** Built: static repositories in a cloud bucket, behind an HTTPS server, or in a
  local directory, with channels and DNS-based publisher key discovery.
- **Installing on machines and in CI.** Built: `ops`, the setup script, and the
  [setup-orbital](https://github.com/platform-engineering-labs/setup-orbital) GitHub Action.
- **Containers.** Partly: [ooci](https://github.com/platform-engineering-labs/ooci) builds,
  publishes, signs, and verifies OCI images. Not built: Orbital building images directly from
  Treefiles (goal 3).
- **Self-updating applications.** Partly: programs can embed the libraries to install and
  update packages (including themselves) without shelling out to `ops`. Not built: a
  ready-made self-update flow and user-facing update prompt.
- **Cohesive toolset.** Partly: packages, keys, object stores, and OCI images each live in
  their own libraries (in Rust, with matching Go ports for packages, keys, and stores). Open:
  how much of the surrounding workflow, such as publishing signing keys to DNS, should be
  folded into `ops`.
- **Fleet visibility and promotion.** Not built: tracking which versions are deployed across
  machines and promoting releases across channels as they prove out.

## Libraries in other languages

Orbital is a library first, with `ops` as its CLI. Programs written in other languages should
be able to do everything `ops` does (install packages, manage trees, read repositories, and
verify signatures) without shelling out to `ops`.

- **Rust.** Built: this repository, which is the reference implementation and owns the shared
  test vectors.
- **Go.** Built: [orbital-go](https://github.com/platform-engineering-labs/orbital-go), which
  tracks the Rust library release for release.
- **Swift.** Not built. Wanted: a Swift library so macOS and iOS apps can embed Orbital
  directly. Open: whether to write a third native implementation held to the same test vectors
  (like Go) or wrap the Rust library via FFI.

## Security

Orbital's trust model comes from [opki](https://github.com/platform-engineering-labs/opki): a
publisher's keys are X.509 certificates published in DNS and protected by DNSSEC, and every
package is signed by one of them. The items below start in `opki` and flow into Orbital.

- **Post-quantum readiness.** Not built. All current signing relies on classical algorithms:
  Ed25519, ECDSA, and RSA in `opki`, with DNSSEC underneath. Hashing isn't at the same risk:
  package contents and signed payloads already use SHA-512.
  - Wanted: post-quantum publisher certificates and package signatures (ML-DSA). `opki` was
    designed so this is an addition rather than a redesign: signatures name their algorithm,
    large certificate records can span multiple DNS records, and a domain can run a
    post-quantum hierarchy alongside its classical one before retiring the classical records.
  - Open: timing. Because keys are discovered through DNS, post-quantum certificates won't
    provide end-to-end protection until DNSSEC also supports post-quantum algorithms, which
    aren't standardized yet. Packages signed today also remain verifiable only as long as
    their classical signatures are trusted, so migrating already-published packages is part of
    the design.
- **Blockchain-based key distribution.** Open: exploring publishing and looking up publisher
  certificates on a blockchain as an additional key-discovery mechanism alongside DNS (not
  replacing it). No network has been chosen and nothing is built. Certificate formats, key
  names, signatures, and verification rules would remain unchanged; only how certificates are
  published and discovered would be extended.
- **Signing key storage.** Partly: signing keys are stored in an owner-only file. Not built:
  encryption at rest, OS keychain integration, and hardware security keys.
