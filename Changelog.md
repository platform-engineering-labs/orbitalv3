# Changelog

Notable changes to orbital, newest first. Versions follow [semantic versioning](https://semver.org);
while the version is 0.x, a minor release may change the API.

## v0.21.0 - 2027-01-02

Changed (breaking, library API):

- **Removed `Open::managed_repositories` and the rewrite of the stored repository list on
  open.** Opening a tree no longer changes its stored list under any option: the reconcile
  step that added, changed, and removed stored entries on every writable open is gone, with
  no alias or deprecated shim.
  - **What replaces it for a program that embeds Orbital:** `Open::repositories` and
    `Open::named_repositories` (below), which give the repositories for one open without
    storing them. This is now the only way to say a tree's repositories when opening it.
  - **What replaces it for creating a tree:** `Open::initial_repositories(entries)`, the
    stored list a new tree starts with when `Open::init` creates it. It applies to `init`
    only. Passing a non-empty list to `open` on an existing tree is `invalid-request` (it was
    previously applied on a writable open and silently ignored on a read-only one); an empty
    list is accepted and does nothing. Trees opened with a Treefile take the Treefile's
    repositories, as before.
  - Migration: replace `.managed_repositories(x).init(..)` with
    `.initial_repositories(x).init(..)`, and `.managed_repositories(x).open()` with
    `.repositories(x).open()`. Note the difference: the latter no longer writes `x` to the
    tree, so a later open without it (including `ops`) sees the tree's stored list unchanged.
  - `ops` behavior is unchanged: `ops tree init`, the v0.2 tree upgrade, and Treefile tree
    creation use the starting list.

Added:

- **Repositories can be supplied for a single open (library only).**
  `Open::repositories(entries)` and `Open::named_repositories(named)` give the repositories a
  tree uses for that open, by address or by short name (`publisher/name`, resolved through the
  publisher's DNS records). They replace the tree's stored repository list entirely for that
  open: the stored list is not read for what is available, is not merged, and is never
  written, whether the tree is opened read-only or writable. An empty list means no
  repositories at all.
  - They apply everywhere the tree's repositories are read: status, releases, search, name
    resolution, proposing and applying changes, fetching, `Orbital::repository` (including
    publishing), `Orbital::repositories`, and refresh, which refreshes the supplied
    repositories only. A per-open `channels` override still applies on top.
  - Only cache is kept, in the tree's `cache` directory keyed by `publisher/name`: the
    refreshed metadata, and a new `metadata/<publisher>/<reponame>/address` file recording
    where the repository was last reached. A later read-only open that supplies the same
    repository sees the cached metadata with no refresh, and a short-named repository is found
    at its last address with `offline` security. When a repository is reached at a different
    address than the cache recorded, its metadata is read in full again.
  - A short-named repository that the cache has no address for is resolved when the tree is
    opened; with `offline` security that is `invalid-request`. A repository that has moved is
    reported as usual, and the new address goes to the cache, not to the stored list.
  - Opening a tree with a Treefile (`with_treefile`, `with_intent`) and these is
    `invalid-request`. `add_repository`, `update_repository`, and `remove_repository` are
    `invalid-request` on a tree opened this way. With `Open::init`, a new tree starts with the
    `initial_repositories` list (or none), and the supplied repositories apply to the returned
    open tree without being stored.
  - `Tree::set_repositories`, `Tree::repositories`, `Tree::repository`,
    `Tree::repositories_given`, `Tree::last_reached`, and `Tree::address_path` expose the same
    at the tree layer. `ops` does not use this and has no new option.
  - `cache_clean` on a tree opened this way keeps the cache of both the stored list and the
    supplied repositories. On a tree opened without them (including by `ops cache clean`), the
    cache of repositories that are not in the stored list is deleted, as before.

## v0.20.0 - 2027-01-02

Changed:

- **`ops tree init NAME PATH` now creates a ready-to-use tree.** It configures the
  `platform.engineering/pel` repository by short name on the `stable` channel and installs
  the latest `platform.engineering/orbital` (`ops`) package for the tree's platform
  (honoring `--os` and `--arch`). Output shows the install progress followed by the tree
  creation summary; `--json` outputs a single object with `current`, `repository`, and
  `installed` alongside `name`, `path`, and `platform`. It runs non-interactively and records
  no intent (it is equivalent to adding a repository and installing a package, not applying a
  Treefile). Network access is required; if lookup, refresh, or installation fails, nothing
  is left on disk or registered, and the error hint suggests `--empty`. With `--force`, the
  repository is resolved before any existing tree is destroyed.
- **`ops tree init NAME PATH --empty` preserves the previous offline behavior:** an empty
  tree with no repositories or packages and no network calls. Human output for the host
  platform is byte-for-byte unchanged; JSON output includes the same keys as a ready-to-use
  tree, with `repository` and `installed` set to `null`. Scripts that create a tree to
  publish from or populate manually should pass `--empty`.
- **Cross-platform trees are no longer made the active tree automatically.** `ops tree init`
  (with or without `--empty`), `ops tree add`, `ops apply` (when creating a tree), and
  `ops tree upgrade` register a foreign-platform tree without setting it as current even when
  no tree is active yet, printing a note mentioning `ops tree switch NAME` instead of a
  `PATH` export line. `ops tree switch` behavior is unchanged.

## v0.19.0 - 2027-01-02

Changed:

- **Renamed `ops opkg validate` to `ops opkg verify`** for consistency with `ops tree verify`
  and `ops repo verify`. The old subcommand name has been removed.
- **Fixed the `PATH` line printed by `setup.sh`:** it now prints
  `export PATH=".../orbital/current/bin:$PATH"` (matching `ops tree switch`) instead of the
  individual tree's `bin` directory, and prints nothing if it is already on `PATH`.
- **Renamed archive verification in the library to `verify_archive`**
  (`engine::foundation::verify_archive` and `Orbital::verify_archive`, previously `validate`).
  `validate` methods now strictly mean structural validation (headers, requirements,
  Treefiles) without checking publisher trust.
- **Custom `--help` layout across all `ops` commands:** every command renders its description
  followed by uppercase section headings (`USAGE`, `ARGUMENTS`, `OPTIONS`, `GLOBAL OPTIONS`,
  `COMMANDS`) with aligned two-space indented rows and wrapped descriptions. Literal tokens
  are bold, placeholders are faint, and option metadata (`default:`, `env:`, `values:`)
  appears on dedicated lines under each option instead of trailing brackets. Output adapts to
  terminal width up to 100 columns; `-h` and `--help` match, and piped or `NO_COLOR` output
  keeps the exact same layout without ANSI styling. CLI parse errors are styled to match.

## v0.18.0 - 2027-01-02

Added:

- **Add repositories by short name (`publisher/name`):**
  `ops repo add platform.engineering/pel --channel stable` resolves the repository address
  from the publisher's DNSSEC-validated DNS records via `opki`. Adding by explicit URL still
  works as before.
  - **Dynamic resolution on use:** short-named repositories are re-resolved from DNS whenever
    their store is opened (refresh, fetch, list, publish, etc.), cached once per open tree
    session. Explicit URL repositories are never looked up.
  - **Automatic tracking when a publisher moves a repository:** Orbital logs a warning and
    emits an event (`a.example/main is now at ..., it was at ...`), updates the cached
    address, and re-fetches metadata from the new location while verifying signatures against
    the publisher's keys as usual.
  - **Offline behavior:** under `--security offline`, no DNS lookups are performed and cached
    addresses are used. Adding a new short-named repository offline fails with
    `invalid-request`.
  - **Error handling:** DNS lookup failures return `trust-lookup`, missing records return
    `no-such-repository`, and mismatched records return `invalid-repository`. During
    `ops refresh`, a failing repository is skipped without aborting other repositories.
  - **`ops repo list`** now displays an `added by` column (`name` or `address`) and includes
    `by_name` in `--json` output, showing the last resolved address for short-named entries.
- Library additions: `TrustLookup::repositories` (implemented by `Online`), `Tree::resolve`,
  `Tree::located`, `TrustEntry::named`, `Orbital::resolve_repository`, and `Event::Moved`.
  Custom `TrustLookup` implementations that do not override `repositories` return
  `invalid-request` for short-named lookups; wrappers should forward `repositories`.
- **Short-named repositories in Treefiles:**
  `repositories { new { name = "platform.engineering/pel"; channels { "stable" } } }`. Each
  repository entry takes either `name` or `address` (listing the same repository both ways in
  one Treefile fails with `invalid-treefile`).
  - `ops apply` resolves short names before modifying or creating a tree, failing fast with
    `no-such-repository`, `invalid-repository`, or `trust-lookup` (or `invalid-request` if
    new under `--security offline`).
  - Recorded intent stores the short `name` rather than the resolved URL, so a moved
    repository does not trigger a spurious diff and `ops intent show` preserves `name`.
  - Layered Treefiles can specify a repository by either `name` or `address`.
  - `ops plan apply` resolves and displays each short-named repository's current address
    without changing the tree.
  - Library additions: `Treefile::named` and `engine::NamedRepository`
    (`Treefile::repositories` continues to hold explicit-address entries).
- **`setup.sh` now defaults to `platform.engineering/pel` by short name** (falling back to an
  explicit `address` when `--repo` or `OPS_REPOSITORY` contains `://`). Installing `v0.17.1`
  or earlier via `setup.sh` requires passing an explicit URL with `--repo`.
- **`ops tree upgrade` supports short-named repositories in Treefiles:** addresses are
  resolved before staging so lookup failures leave the original tree untouched.
  - Library additions: `Treefile::entries`, `Treefile::found_entries`,
    `tree::repository_records`, `Tree::set_repository_records`, and
    `engine::RepositoryRecords`.

## v0.17.1 - 2027-01-01

Changed:

- **Upgraded `ostore` to `v0.1.1`**, fixing five storage edge cases: unusable explicit
  credentials now fail on open instead of falling back to anonymous access, interrupted
  listings return an error instead of truncated results, conditional writes against a missing
  bucket return an error instead of retrying as a conflict, and read errors report the object
  key and bytes read.
- **Delegated store URL validation to `ostore::locate`:** `repository::Address` now relies on
  `ostore` for scheme, host, bucket, Azure account/container, and disallowed URI component
  checks while enforcing Orbital's own rules (URI required, trailing `publisher/reponame`,
  Azure container segment, `ops://` not yet supported). Invalid addresses still return
  `invalid-repository`, with clearer `ostore` error messages.
- **Early validation of Azure account and container names:** invalid `az://` names (such as
  uppercase account names or two-letter containers) now fail immediately at address parsing
  with `invalid-repository` instead of later when opening the store.
- **Trimmed `testdata/vectors/addresses.json` from 53 to 43 cases:** removed 17 store-only
  cases now covered by `ostore`'s `urls.json` and added 7 Orbital-specific address cases.
- **Updated `Design.md` (`Stores` section)** to defer store semantics and error codes to
  `ostore`'s `Design.md` and document only how repositories use stores.

Fixed:

- **`file:///` and `file://` now return `invalid-repository`** instead of panicking during
  address parsing.

## v0.17.0 - 2026-12-31

Changed:

- **Repositories use [ostore](https://github.com/platform-engineering-labs/ostore) `v0.1.0`
  directly for storage**, replacing the crate's own filesystem, memory, HTTPS, S3, Google
  Cloud Storage and Azure Blob Storage implementations.
  - `orbital::ostore` is re-exported under the `repository` feature, and `Repository`,
    `tree::Backends`, `engine::Online`, `engine::Counted` and `ops bootstrap publish` take
    `ostore::Source` and `ostore::Store` directly.
  - `repository::{Source, Store, MemoryStore, FsStore, HttpSource, HttpAuth, S3Store,
    S3Credentials, GcsStore, GcsCredentials, AzureStore, AzureCredentials, ObjectKey, Prefix,
    Object, Got, Tag, When, Wrote, Size}` are removed; use `orbital::ostore` instead.
    `repository::{marker_key, metadata_key, archive_key, is_archive, platform_prefix,
    CACHE_IMMUTABLE, CACHE_MUTABLE}` remain for orbital's own object keys and `Cache-Control`
    values.
  - `Error::Ostore` wraps `ostore::Error` and exposes its error codes directly (for example
    `invalid-store` when opening a bucket whose feature is not enabled).

## v0.16.0 - 2026-12-31

Added:

- **`ops cfg show sys` says what the machine is**: `cores`, `memory`, `hostname`, `fqdn`,
  `domain`, `os`, `os_version` and `arch`. It is found each time it is shown, and cannot be
  set.
  - **`fqdn` and `domain` are what the machine itself says**, in its name, `/etc/hosts` and
    `/etc/resolv.conf`. Nothing is looked up, so they are the same with no network.
  - **In a container it says what the container is held to**, from Linux's cgroups of either
    version: `cores_limit`, which may be a part of a processor, and `memory_limit`.
  - **`cores_usable` and `memory_usable`** are the lesser of what the machine has and what
    it is held to, and are right on a machine, in a virtual one and in a container.
- **A Treefile says what the tree is told**, in a `config` block, by namespace:
  `config { ["app"] { port = 8443 } }`. A namespace a Treefile says is exactly what it says
  when it is applied, and `ops apply --layer` adds to it. A namespace that no Treefile says,
  set with `ops cfg set`, is left as it is. `tree`, `properties` and `sys` are not said.
- **A tree's database is version 4**, with the table `rendered`. One of an earlier version
  is read as it is and made version 4 when it is first changed: an older `ops` does not
  open it after that.
- **A setting may be a listing or a mapping**, where a Treefile says one: its type is
  `other`, and its value is JSON.
- In the library: `tree::Facts`, `Limits`, `limits` and `SYS`; `Treefile::config` and
  `engine::treefile::RESERVED`.
- **A package says its templates**, each a `Template` action of its Opkgfile: the `path` that is
  written when a tree is configured, a `name`, and the `source`, a file of the package that is
  the template, named `.otpl`. `owner` and `group`, left out, are the build's, and `mode` is `0o644`.
  - **A manifest holds one to its rules**: its source is a file of the same package, no two
    have one name, and its path is no other action's, with nothing beneath it.
  - **A build is refused** where something is at a template's path in the directory it is built
    from, and where its source is not a file the package has.
  - **`ops opkg contents` and `ops contents` list it** with its name and its source, and as
    JSON with `kind` `template`, `name` and `source`.
  - **Nothing is written for one yet.** Extracting an archive writes none, and a tree passes it
    over until configuring is built.
  - **An `ops` from before this refuses a package that has one**, as an action it does not
    know. The format version is still 1.
  - In the library: `Action::Template`, `Template`, `Template::check_name`,
    `build::Declared::Template` and `Builder::template`.

- **A package has templates, and a tree is configured.** A template is a file of the
  package, named `.otpl`, with Pkl in it: `<%= cfg.app.port %>`, `<% for (x in xs) { %>`.
  The package says in its Opkgfile where what it writes goes.
  - **`ops configure [PACKAGE…]`** evaluates the templates of every installed package, or
    of those named, and writes what they come to. **`ops apply --configure`** does it after
    what is applied, and **`ops plan configure`** says what would be written.
  - **A template reads** what the tree was told, as `cfg`; its package, as `pkg`; the tree,
    as `tree`; and the machine, as `sys`. It reads nothing else, so configuring needs no
    network.
  - **Every template is evaluated before anything is written**, and one that cannot be says
    which it is and its line.
  - **What is written is its package's**: it is recorded with its digest, removed with the
    package, found by `ops tree verify` where it was changed, and written again by
    `ops tree repair`. One that was changed by hand is written over.
- **A tree has templates of its own**, in its Treefile's `templates` block: one in the
  place of a package's of the same name, or beside them. Its text is said there, or is in a
  file beside the Treefile, which is kept with the tree. `ops intent show` says them.
- **A property is given when a tree is configured**, where its Treefile marks it
  `@Runtime`: `ops configure --port 8443`, and `ops plan configure`. The tree's Treefiles
  are evaluated again, and only what the tree is told and its templates are taken: a value
  that would change the packages or the repositories is refused. What was given is
  remembered. A property that is `@Sensitive` too is refused.
- In the library: `engine::template` (`compile`, `render`, `roots`), `Orbital::configure`
  and `plan_configure`, `configure_given` and `plan_configure_given`, `Property::runtime`,
  `TreeTemplate` and `Treefile::templates`, `IntentLayer::files`, `engine::Written`, `Tree::write_rendered` and `rendered_faults`,
  `tree::Rendered`, `State::rendered` and `set_rendered`, and `Kind::Template`.

Fixed:

- **A repository on this machine, over plain `http`, is read without the machine's
  certificates being loaded.** They were loaded for every repository over HTTP, used or
  not, which on a Mac asks the keychain.

## v0.15.4 - 2026-12-30

Added:

- **The setup script gives what follows a `--` to `ops apply`**, with the Treefile it was
  given: the options that are the Treefile's properties, as in `sh setup.sh --treefile
  Mine -- --channel beta`. So an installer that wraps the script takes properties.

## v0.15.3 - 2026-12-30

Changed:

- **The setup script fetches nothing but over https**, with TLS 1.2 or later, and follows a
  redirect only to https: a download that is redirected to plain http is refused, where it
  was fetched and then held to its digest.
- **A resolver that is not asked over https is refused** by the setup script: one named in
  `OPS_SETUP_RESOLVERS` says whether it validated an answer, which is worth what the
  connection to it is.

## v0.15.2 - 2026-12-30

Added:

- **The setup script takes `--layer`**, with a Treefile: the Treefile is laid over what the
  tree has, as `ops apply --layer` does, so that what it lists is added and nothing is
  removed. An installer that wraps the script with its own Treefile is run again and again,
  and on a tree that holds other things.

Changed:

- **A Treefile that is laid over itself is recorded once.** `ops apply --layer FILE` run
  again with the same Treefile, as it was written, does not add to the Treefiles the
  tree's intent is from.

## v0.15.1 - 2026-12-30

Changed:

- **The setup script takes what to install as a request**, as `ops install` does: `sh
  setup.sh orbital@0.15.1`. With none it is `orbital`, at the newest version published. The
  version a request names is the version of `ops` that is downloaded too.
- **`--version`, `OPS_VERSION` and `OPS_PACKAGE` are gone from the setup script**, and
  `OPS_REQUEST` is the request where none is given as an argument. A version is written
  without a `v` before it.

## v0.15.0 - 2026-12-30

Added:

- **A tree has an intent:** what the Treefiles applied to it said, as one, recorded in its
  database. `ops apply FILE` makes it what the Treefile says, as before, and
  `ops apply` with no Treefile makes the tree exactly what its intent says.
- **`ops apply --layer FILE…`** lays Treefiles over the intent, in order: what they say is
  added, and is what holds where both say. The tree's packages and repositories are added
  to and changed, and nothing is removed. `ops plan apply` takes it too.
- **`ops intent show`** prints the intent as one Treefile that says each thing outright,
  and with `--layers` the Treefiles it is from. **`ops intent clear`** forgets it, and
  leaves the tree as it is.
- **`ops apply --name value` with no Treefile** evaluates the Treefiles the intent is from
  again with that value, and makes the tree what they say now. A Treefile that imports
  other files cannot be evaluated again from the tree, and is given again instead.
- **What each property came to is recorded with the intent**, its default where it was
  given nothing.
- In the library: `Open::with_intent`, `Orbital::intent`, `plan_intent`, `record_intent`,
  `clear_intent` and `propose_outcome`; `engine::work_out`, `Intent`, `Asked`, `TreefileAt`,
  `Change` and `Outcome`; `Treefile::merge`, `to_value`, `from_value` and `to_pkl`.

Changed:

- **A tree's database is version 3**, with the tables `intent` and `intent_layer`. One of
  version 1 or 2 is read as it is and made version 3 when it is first changed: an older
  `ops` does not open it after that.
- **`ops tree upgrade` records no intent**, and keeps no property values: the tree it makes
  has every package the old one had, which its Treefile need not list. The tree has no
  intent until a Treefile is applied to it.
- **A tree no longer keeps `.ops/Treefile`.** One that an older `ops` kept is not read: the
  tree has no intent until a Treefile is applied to it again.
- **`security` and `history` have no default in the Treefile schema**, so that a layer that
  does not say them leaves them as they are. Where no Treefile says, they are `default` and
  5 as before. `Treefile.security` and `Treefile.history` are optional in the library.
- **The error for `ops apply` with nothing to apply is `no-intent`**, where it was
  `no-treefile`. An intent that cannot be evaluated again is `not-replayable`.
- **`ops apply --json` and `ops plan apply --json` say `intent`**, with the Treefiles that
  were given, whether they were laid over the intent, and whether it is the intent as
  recorded, where they said `treefile`.
- **A value given for a property that one of several Treefiles lacks is not an error**, as
  long as one of them has it. `Treefile::resolve` gives an `Evaluated`.
- Removed from the library: `Open::with_treefile_at`, `Orbital::treefile_at`,
  `keep_treefile`, `kept_treefile` and `keep_properties`, and `tree::TREEFILE`.

- **Pkl is evaluated by `pklr` 9.0.1.** It refuses some things that Pkl refuses and 8.0.0 let
  through, so a Treefile or Opkgfile with such a mistake in it is now an error.
- **A mistake in a Treefile or an Opkgfile is said with its line and column**:
  `Cannot find property `chanel` … (Treefile, line 13, column 95)`.
- **The class of a Treefile's properties need not be named `Props`.** It is whichever class
  `properties` is declared to be.
- **A property that is no `String`, `Int`, `Float` or `Boolean` is no option**, and cannot be
  given a value: it has the value the Treefile gives it. Before, it was an option, and what
  was given was written as whatever it looked like. In `ops plan apply --json` and in the
  libraries its type is `other`, where it was `unknown`.
- A property of a type by another name, `UInt16` or a `typealias` of the Treefile's own, is
  known for the `Int` or `String` it is whether or not it has a default.

## v0.14.0 - 2026-12-29

Added:

- **A Treefile can take properties**, so that one Treefile makes more than one tree. It
  extends `orbital:/treefile.pkl` and declares them as the members of a class `Props`, each
  with its type, constraints, default and doc comment, and reads them as
  `properties.<name>`. Treefiles that amend the schema are as they were.
- **Each property is an option of `ops apply`, `ops plan apply` and `ops tree upgrade`** for
  that Treefile: `ops apply --channel beta`. `--help` lists them with what the Treefile says
  of each. A property named as an option of `ops` is refused.
- **A tree remembers the values it was applied with** and uses them again when an option is
  not given. `--reset-properties` ignores them. A property marked `@Sensitive` is not
  remembered.
- **A tree keeps the Treefile it was applied with,** at `.ops/Treefile`, and `ops apply` with
  no path applies it again. With the remembered properties, `ops apply --channel beta` or
  `ops cfg set properties.channel beta` followed by `ops apply` changes a tree with nothing
  else at hand. A Treefile that imports other files is not kept, and `ops` says so.
- `ops` warns when a property marked `@Sensitive` is not given: it is not remembered, so it is
  then its default, whatever it was the time before.
- **`ops cfg`** shows and changes what a tree remembers by hand. `ops cfg set
  properties.channel beta` is used the next time a Treefile is applied without `--channel`,
  `ops cfg unset properties.channel` makes it the Treefile's default again, and `ops cfg show`
  lists everything, one namespace, or one value.
- In the library: `Orbital::keep_treefile`, `Orbital::kept_treefile`, `Orbital::set`,
  `Orbital::unset`, `Orbital::settings`,
  `Treefile::properties`, `Treefile::load_with`, `Treefile::resolve`,
  `Open::with_treefile_at`, `Orbital::treefile_at`, `Orbital::properties` and
  `Orbital::keep_properties`.

Fixed:

- `ops apply -` on a tree that root owns: `ops` runs itself again under `sudo`, and what ran
  again found nothing left on standard input. What was read is now put back for it.

Changed:

- **A tree's configuration is in its database, and `tree.pkl` is gone.** What a tree is (its
  platform, `security` and `history`) is the namespace `tree` of `config`, so a tree is
  opened without evaluating Pkl. A directory is a tree by having a tree's database at
  `.ops/state.db`. An existing tree's `tree.pkl` is not read: a tree that does not say what it
  is in its database is taken to be for this machine, with the defaults.
- **`ops apply` and `ops plan apply` no longer read `Treefile` from the current directory.**
  With no path they apply the Treefile the tree keeps, and fail with `no-treefile` where it
  keeps none. Name the file to apply one: `ops apply Treefile`.
- **`ops tree config` is replaced by `ops cfg`**: `ops cfg show tree`, `ops cfg set
  tree.security offline`, `ops cfg set tree.history 10`. The platform cannot be changed.
- **`reversible` is `history`**, in a Treefile and as a tree's setting: how many of the last
  transactions keep the packages they removed in the cache, so that they are reversed without
  downloading. It was never whether a transaction could be reversed, which the old name said.
  A Treefile that says `reversible` is refused, as any setting that is not known is.
- In the library, `TreeConfig::load` and `to_pkl`, `Tree::open_given` and `init_given`, and
  `Open::config` are removed: there is nothing to give a tree that it does not keep itself.
- **A tree's database is version 2**, with a `config` table for what a tree is told. A tree
  from before is read as it is, and upgraded the first time it is opened to be changed.
  **An `ops` older than this cannot open a tree once a newer one has changed it.**

## v0.13.0 - 2026-12-29

Added:

- **`ops tree verify`** compares what is in the tree with what its packages installed: that
  each directory, file and symlink is there, a file's size and contents, where a symlink
  points, and permissions, and owners too in a tree owned by root. It lists every difference
  and exits with status 1 if there is one. It takes package names to check only those.
- **`ops tree repair`** fixes what `tree verify` finds. Permissions, owners and symlinks are
  corrected in place and missing directories are made. A file that is gone or changed is
  extracted again from its package, which is downloaded and verified if it is not in the
  cache. Only the affected files are written. What cannot be fixed is listed with the reason.
- In the library these are `Orbital::verify` and `Orbital::repair`, over `Tree::verify`,
  `Tree::repair`, `verify_files` and `repair_files`.

## v0.12.0 - 2026-12-29

Added:

- **A repository in a container of Azure Blob Storage**, at `az://account/container/path`,
  wherever an `s3://` or `gs://` one is taken: read, published to, made with `ops repo init`,
  and where `ops bootstrap publish` puts programs. The storage account is first in the
  address, so nothing is configured. It uses the credentials Microsoft's own tools find: a
  service principal in the environment, a workload identity, a managed identity, or
  `az login`. With none a container is read as anybody may read it. In the library it is
  behind the `azure` feature, which is off unless asked for, as `AzureStore`.

Changed:

- **`ops repo check` is `ops repo verify`.** It does what it did, and the old name is not
  taken.
- **`ops` is released without its symbols**, which were near a third of it: about 42 MB on
  macOS where it was 60 MB, with the client for Blob Storage added.

## v0.11.0 - 2026-12-28

Added:

- **A repository in a Google Cloud Storage bucket**, at `gs://bucket/path`, wherever an
  `s3://` one is taken: read, published to, made with `ops repo init`, and where
  `ops bootstrap publish` puts programs. It uses the credentials Google's own tools find, and
  with none a bucket is read as anybody may read it. In the library it is behind the `gcs`
  feature, which is off unless asked for, as `GcsStore`.

## v0.10.1 - 2026-12-28

Changed:

- **The setup script is laid out as `ops` is**, for a person at a terminal: a mark and a color
  for what happened, a spinner while the releases are looked up and `ops` is downloaded, a
  question as a question, and what to do about an error on a line of its own. To a pipe or a
  file it says what it said, with the hint of an error on a second line.
- It says the line about your `PATH` once, where it said it twice for a new tree.

Fixed:

- `ops` styled what it wrote to standard error by whether standard output was a terminal, so
  an error kept in a file had color codes in it where the output was read at one.

## v0.10.0 - 2026-12-28

Changed, in what `ops` says to a person at a terminal. What it says to a pipe or a file, and
with `--json`, is as it was.

- **A change is laid out as what it does:** packages under Install, Update and Remove, an
  update as one row with the version it had and the one it gets.
- **Progress is shown and then gives way:** a spinner for a refresh, a bar for each download
  with its size, speed and time left, a spinner for each package installed or removed. Each
  ends as one line, with how long it took.
- **Tables have no borders**, and a version is said without its build time, with the day it
  was built beside it. `ops status` says a package and its summary once, and marks the
  release that is installed.
- **Errors, warnings and notes** are a headline with the detail in under it, and what to do
  about it on a line of its own.
- Marks have ASCII forms where the terminal's locale is not UTF-8, and nothing is said by
  color alone.

Changed, in the library and in what is said to everyone:

- **What to do about an error is apart from its message.** `Error::hint` says it, and
  `hint_of` says it of a code. The message says what went wrong and no longer what to do:
  `a.example/app is frozen`, where it said `… is frozen: thaw it before changing it`. The
  codes that have a hint are `frozen`, `busy`, `unfinished-transaction`, `no-trust`,
  `trust-lookup`, `ambiguous` and `no-tree`.
- `ops` says the hint on a line of its own, `hint: …`, and with `--json` in `error.hint`,
  which is `null` where there is none. Where it has a command or a flag for it, it says that.

Fixed:

- A repository that could not be refreshed was warned of twice, as `warn:` and as `warning:`.

## v0.9.1 - 2026-12-28

Fixed:

- `ops tree upgrade` holds the old Orbital's lock on the tree while it reads and adopts it, and
  does not upgrade a tree that an old `ops` is changing.
- The setup script, with `--no-register`, printed what `ops` said along the way after its
  result. It is passed on as it is said.

## v0.9.0 - 2026-12-28

Added:

- **`ops tree upgrade [FILE]`** makes a tree that Orbital 0.2 made one of this Orbital, where
  it is. The tree keeps every package it has, with each file's digest read from the file in
  the tree. Its repositories are replaced by the Treefile's. What an update needs is fetched
  and verified first, and a failure until then leaves the tree as it was. Then its packages
  are updated, and what the Treefile lists that is missing is installed. What the old Orbital
  kept is left in `.ops-v2` in the tree.
- **The setup script upgrades a tree that Orbital 0.2 made**, where it refused one: it says
  what the upgrade does, asks, and runs `ops tree upgrade` with the Treefile it has.

Fixed:

- The setup script took a tree of Orbital 0.2 whose configuration lists no repositories for
  a current tree, and failed when it used it.

## v0.8.0 - 2026-12-28

Changed, in what `ops --json` says. A command now says the same keys every time: a value there
is none of is `null`, an empty list is `[]`, and no key is left out or named for what happened.
Most commands did so already. These did not, and changed:

- `ops repo init` says `repository`, `address` and `emptied` (true or false). It said `made`
  or `emptied`, with the repository's name under whichever it was, and `address` only where
  one was given.
- `ops tree destroy` says `name` and `path`, the name `null` where the tree was given by
  `--tree`. It said `destroyed`, which was the name in one case and the path in the other.
- `ops bootstrap publish` says `published`, `dry_run` and `withdrawn` always. A dry run said
  `would_publish` in the place of `published`, and no `withdrawn`.
- `ops status` says `versions` always: `null` without `--builds`.
- `ops contents` and `ops opkg contents` say `size` and `target` for every entry, `null` where
  an entry has none.
- A change that had nothing to do says `fetch` and `marks`, empty, as one that was applied
  does.

Fixed:

- `ops opkg dump` printed the manifest's fields in alphabetical order. It prints them in the
  order they are written in: the header's fields, ending with `requirements` and `metadata`,
  and then `actions`, each action beginning with its `type`.

## v0.7.0 - 2026-12-28

Added:

- **`ops opkg dump ARCHIVE`** prints an archive's manifest as it is stored: the header, every
  directory, file and link with its owner, mode, digest and place in the archive, and the
  signatures. It is JSON, indented for reading, or on one line with `--json`.

- **`--security default|offline`, on every command**, says how publisher keys are checked for
  that run, whatever the tree's configuration says. `offline` uses the keys the tree has
  stored and looks nothing up, which is the way through when a lookup fails and the stored
  keys have expired; it warns each time, since withdrawn keys are not found out. Nothing is
  written, and there is no environment variable for it. `ops tree config --security` sets the
  tree's own setting, as before.
- `Open::security` says the same for a tree a program opens, with `Tree::set_security` and
  `Tree::security`.

- **`ops repo set`** changes the settings of one of the tree's repositories: its channels,
  publish address, priority, how many versions are kept, and whether it is used.
- **`ops update --refresh`**, as `install` and `fetch` have. **`ops plan apply -`** reads the
  Treefile from standard input, as `apply` does.
- `ops transaction list` says when each transaction started, and `transaction show` says that
  and what it was asked to do. `ops contents` says the size of each file, and both it and
  `ops opkg contents` say what a link points to.

Fixed (from a review of the command line, issue 4):

- **`ops tree destroy NAME` with `OPS_TREE` set destroyed the tree `OPS_TREE` named** and not
  the one that was typed. A name that is typed is now the tree; a name and `--tree` together
  are refused; and the prompt says what `--purge` deletes however the tree was named.
- `ops --json repo check` printed two JSON values when a repository was not sound. It now
  prints one, and ends with 1.
- `ops freeze` and `ops thaw` with no package did nothing and ended with 0. A package is now
  required.
- `ops plan install --refresh` was accepted and ignored. A preview takes no `--refresh`.
- `ops opkg sign`, and `opkg build --sign`, left the archive readable only by its owner. It
  keeps the permissions it had.
- `ops` built without the `bootstrap` feature listed `bootstrap` in its help.
- A progress bar was left on the screen when a download failed.
- `ops keypair remove` now asks before it deletes a key, and `ops tree init --force` asks only
  where there is a tree to destroy.

Changed:

- **Help:** the options every command takes are under "Global Options"; `--os` and `--arch`
  list what they may be, and a value that is none of them is refused by the command line
  (exit 2) and no longer as `invalid-platform`; the exit statuses are in `ops --help`; several
  descriptions were corrected.
- **`ops opkg build --output-path` is `-o, --output`**, as `fetch` and `opkg extract` have.
  `--output-path` still works.
- `ops status` says the package once, above the table, and no longer in every row.
- `ops --json freeze` and `thaw` say each package as `publisher/name`.
- **`ops repo reset` is gone: `ops repo init --force` (`-f`) empties a repository that already
  exists.** It asks first, and it works by address as well as by a tree's repository name.
  Without `--force`, a repository that exists is left alone, as before. A store that holds
  something other than a repository is never emptied, forced or not. The library keeps
  `init` and `reset` as two functions.
- **`ops repo prune` and `ops repo gc` are gone: `ops repo clean` does both.** It removes old
  versions from the index and then deletes the archives nothing lists. `--keep COUNT` says how
  many versions to keep for that run; without it the repository's own setting is used.
- **`ops publish --keep COUNT`** overrides the repository's setting for one publish.
- **`ops repo add --prune` is now `--keep`**, and `ops repo list --json` says `keep` where it
  said `prune`. The field of a Treefile is still `prune`.
- **`ops info` and `ops opkg info` show tables**: the package, then what it requires, then its
  metadata, the last two only where there is any. Their JSON gained `publisher`, `originator`
  and `metadata`, and that of `ops opkg info` now has `package` as the name and `version`
  beside it, with `description` and `requirements`, as `ops info` has.
- **`ops tree destroy --nuke` is now `--purge`**, and the library's `Orbital::nuke` and
  `Tree::nuke` are `purge`.

## v0.6.1 - 2026-12-26

Changed:

- **An update does not pass the first repository that has a package.** Where that repository has
  nothing newer than what is installed, the package stays, whatever a later repository has, and
  `ops status` and `Releases::update` say there is no update. v0.6.0 moved to the later
  repository's newer version, which let a later repository get past one that was put first. A
  later repository's version is still installed when it is named, and when something needs it.
  This is a rule of the solver, and the `solve.json` and `releases.json` vectors changed with
  it.

## v0.6.0 - 2026-12-24

For a program that embeds the library, so that it needs no arithmetic on versions:

- `Orbital::releases` gives the releases of a package, the builds of one release taken together:
  which is installed, which are newer and older, the newest, the one an update would move to,
  a release by a version that was typed, and the newest that is at least a version.
- `Query`, with `Orbital::search` and `Orbital::installed_matching`, finds packages by the
  metadata of their headers and by text.
- `Orbital::own_package` and `owner_of` say which installed package a program, or any file of the
  tree, belongs to.
- `Proposal::changes` and `Applied::changes` say what a change does to each package: the version
  it had and the version it has.
- `Open::config` opens a tree with its configuration given, and `tree.pkl` is not evaluated.
  `Open::channels` reads every repository in the channels that are given, for that instance
  alone: nothing is written to the tree.

Changed:

- **An update does not move a package to an older version.** Where all there is to install of a
  package is older than what is installed, it stays, though no repository has the installed
  build, or a repository that comes first has only older ones. This is a rule of the solver, and
  the `solve.json` vectors changed with it.
- **A version that is named is installed**, in the place of the build that is there, whether it
  is newer or older: `ops install name@1.2.0` is how a package is moved back.
- `ops status <package>` lists one row to a release, and `--builds` lists every build. With
  `--json` it has a `releases` array, and `versions` only with `--builds`.

## v0.5.2 - 2026-12-24

- opki is v0.4.0 and pelz is v0.2.0, which are on `pklr` 8.0.0 as orbital is. A program that
  uses orbital with opki or pelz moves to these with it.

## v0.5.1 - 2026-12-24

- `setup.sh --version VERSION`, or `OPS_VERSION`, downloads that version of `ops` and not the
  newest.
- `setup.sh --no-register` leaves the user's registry of trees and current tree as they are, as on
  a build machine. The [setup-orbital](https://github.com/platform-engineering-labs/setup-orbital)
  GitHub Action runs it so.

## v0.5.0 - 2026-12-24

- `ops apply` is the way a tree is bootstrapped. It refreshes before it plans, which it did not,
  so it now works on a tree it has just created. `ops apply -` reads the Treefile from standard
  input. A tree that `apply` creates is registered, under `--name` or the first free of
  `default`, `default-2` and so on, and the line to add to `PATH` is printed.
- `setup.sh` creates the tree with `ops apply` and a Treefile. `--treefile FILE` or `OPS_TREEFILE`
  (a path, or the Treefile's text) makes the tree match a Treefile of your own, with `ops` in it
  only if the Treefile lists it. Without one, a new tree gets the publisher's repository and
  `ops`, and an existing tree keeps what it has.
- `setup.sh` reuses a tree that is already at the path, and refuses one this `ops` cannot read,
  such as a tree from an older Orbital. A download of the script that is cut off runs nothing.
  Its messages are rewritten, `--help` works when it is piped to `sh`, and it ends with a summary.
- `ops tree init` refuses a name that is already registered before it creates anything.
- `ops` calls itself the Orbital Package System.
- Pkl is evaluated by upstream `pklr` 8.0.0 from crates.io, and no longer by a fork.

## v0.4.0 - 2026-12-24

- Every error, warning and result message is rewritten in plain technical English, in the library
  and in `ops`. Error codes, JSON output and exit codes are unchanged. Programs that matched on
  message text need updating.
- The help of `ops` is rewritten, and lists the commands in groups by what they are for.
- `ops status <package>` lists every available version of the package and marks the one that is
  installed or frozen. It no longer runs without a package: `ops list` shows what is installed.
- Confirmation prompts are questions, and declining one says that nothing was changed.
- The text form of a file conflict between two packages changed, and with it the `state.json`
  test vectors.
- A repository that is already in a tree, and one that already exists where it would be created,
  are reported with separate messages.

## v0.3.0 - 2026-12-24

- `ops` acts on the tree it is in, where no tree is named: the one its own file is under. An
  `ops` that is in no tree acts on the current tree. Before, it was always the current tree.
- The current tree's `bin` is what goes on a `PATH`, and `ops` says the line to add where it is
  not there. `ops tree switch` takes a name or a path, and says so where the tree it makes
  current has no `ops` in it.
- What runs again under `sudo` is told the tree, and neither reads the registry of trees nor
  writes one: the registry is of who asked. Why `sudo` asks is said before it does.
- The first time the registry is asked for by an `ops` that is in a tree, that tree is taken in
  as `default` and made current.
- `setup.sh` makes the tree at `/opt/pel` unless it is told where, with `sudo` where that is
  root's, and makes it the user's current tree. It needs the `ops` of this version.
- `Orbital::for_program`, `Open::name_tree_with` and `on_behalf` in the library.

## v0.2.0 - 2026-12-23

- `ops bootstrap publish`, `list` and `remove` publish a program that is fetched before there is
  an `ops`: where it is fetched from, and its signature in the publisher's DNS. Which platform a
  program is for is read from it. The release of `ops` uses it.
- `ops version` says which `ops` this is. `--version` is no longer a flag of every command.
- `ops repo init` takes the address a repository is to be made at, and needs no tree.
- Every argument a command takes by its place is described in its help.
- Where there is no solution, what cannot be done is said in words, and not by a job's place.
- opki is v0.3.0.

## v0.1.0 - 2026-12-23

The first release: the library, in every layer but credentials, and `ops`, the command line, with
`setup.sh`, which gets it. `ops` is packaged with itself and published to
`platform.engineering/pel`.

It is a rewrite of [Orbital](https://github.com/platform-engineering-labs/orbital), and reads
nothing written by the Go version before it. What follows is what was written of the first layers,
the model and the archive, as they were built.

- The `.opkg` archive, format version 1: a preamble, the manifest in its one form, and the contents
  of each file compressed with Zstandard. An archive has no byte its manifest does not account
  for, and one of another format version is told apart from a broken file.
- Reading an archive: opening checks the layout, and every file is checked against its size and
  digest when it is read. A file is read by its path, without reading the others. A reader bounds
  the memory an archive can make it use: a decompression window of 8 MiB.
- Building an archive from a directory. Modes come from the directory, without the set-user-id,
  set-group-id and sticky bits; owners come from the build's defaults and never from whoever runs
  it; the build time is given, not read from a clock. The same directory gives the same archive.
  Files are compressed several at once, at a level from 1 to 19, which changes how long a build
  takes and nothing about the archive.
- Opkgfiles, written in Pkl and evaluated in process, with no `pkl` installed. An Opkgfile states
  the header and may declare actions, which override what is found in the directory. It reads the
  environment the build runs in, and files, and cannot fetch anything.
- Signing an archive, which writes it again with the signature added and the payload unchanged.
- Extracting an archive into an empty directory, to look at it.
- Solving: which packages to install and remove for what is asked, found with
  [osat](https://github.com/platform-engineering-labs/osat). Jobs install, remove, update and
  upgrade. Packages are kept as new as they can be, or as they are, by the policy. The
  repositories are an order of preference: a package of the first is chosen before a newer one of
  the second, and the second's when the first's cannot be installed. What is installed stays
  unless it is removed, and a frozen package stays as it is. When there is no solution, the error
  says which of the things asked for and held cannot go together.
- Repositories, so far in a directory: a publisher's packages by platform, each in one or more
  channels, with metadata that is a SQLite database and is not trusted. Publishing, putting a
  package in a channel and taking it from one, yanking, pruning, `repair`, `gc` and `check`.
  Two publishers at once lose nothing of either, with no lock held between them. A reader's
  copy of the metadata is fetched only when it has changed, and has only packages whose headers
  verify against the publisher's keys.
- A repository is read over HTTPS, with a name and password or a token if it asks for one.
- A repository in an S3 bucket, with the feature `s3`, which is not on by default.
- Features: `archive`, `https`, `pkl`, `repository` and `solve`, all on by default. Without them the crate is the model
  alone.

- Package names with their publisher, `platform.engineering/formae`, and the references and
  requests a person types, which may leave the publisher out.
- Versions: a semantic version and, for a build, the time it was built. They have one total order,
  and a requirement on a release stands for every build of it.
- Platforms, and which packages run on which host.
- Requirements with the operators `ANY`, `EQ`, `EXQ`, `GTE` and `LTE`.
- Headers and manifests, read strictly from JSON and written in exactly one form.
- Actions for directories, files and symlinks. A path cannot leave the tree, and nothing can be put
  beneath a file or a symlink of the same package.
- Signatures made and verified with [opki](https://github.com/platform-engineering-labs/opki): one
  envelope over the header and one over the whole manifest, so that a header can be verified on its
  own.
- The rules are in `Design.md`, and the test vectors in `testdata/vectors` are the cases
  [orbital-go](https://github.com/platform-engineering-labs/orbital-go) passes too.
