# Design

The behavioral specification for Orbital, written tightly enough that the Go implementation
([orbital-go](https://github.com/platform-engineering-labs/orbital-go)) produces identical
results. Shared test vectors in `testdata/vectors` enforce agreement between the two.
[docs/Plan.md](docs/Plan.md) records the implementation layers and design history.

## Model

What a package is: its name, version, platform, requirements and contents, and the signatures over
them. Nothing here reads a file or a clock.

Two terms are used throughout:

- **A character** is a Unicode scalar value. Lengths given in characters count those.
- **A control character** is one below U+0020, or from U+007F to U+009F. Nothing a package says
  about itself may hold one, with one exception noted below, so that a package cannot write to the
  terminal of whoever lists it.

### Names

- **A package name** is `publisher/name`.
  - **The publisher** is a domain name in opki's normal form: lowercase, IDNA A-labels, no trailing
    dot. It is the domain whose keys sign the package.
  - **The name** is 1 to 64 characters from `a-z`, `0-9`, `-`, `_`, `.` and `+`. It starts with a
    letter or a digit, and does not end with `-`, `_` or `.`.
- **A short name** is the name without a publisher. It is only for what a person types. It never
  appears in a manifest.
- **A reference** is what a person types to name a package: `name`, or `publisher/name`.
- **A package id** is `publisher/name@version`, with a version that has a build time. It names one
  build of one package.

### Versions

A version is a [Semantic Versioning 2.0.0](https://semver.org) version without build metadata,
optionally followed by `_` and a build time: `1.2.3`, `1.2.3-rc.1`, `1.2.3_20261221T093000Z`.

- **The semantic version** is `major.minor.patch`, then optionally `-` and a pre-release.
  - Each of major, minor and patch is decimal digits without a leading zero, and fits in 64 bits
    unsigned.
  - A pre-release is one or more identifiers separated by `.`. An identifier is one or more of
    `0-9`, `A-Z`, `a-z` and `-`. An identifier of digits only has no leading zero.
  - Semantic versioning's build metadata, `+` and more identifiers, is not accepted. The build
    time says which build a version is, and anything else to say about a build goes in the
    header's metadata.
- **The build time** is `YYYYMMDDTHHMMSSZ`: a date and time in UTC, to the second. It must be a
  real date in the proleptic Gregorian calendar, with the hour below 24 and the minute and second
  below 60.
- **A release** is a version without regard to its build time. Two versions are the same release
  when their major, minor, patch and pre-release are the same.
- **A build** is a version with a build time. A package always has one: building stamps it.

**Order.** Versions are ordered by release, then by build time:

1. Major, minor and patch, compared as numbers.
2. A version with a pre-release is before the same version without one.
3. Pre-releases are compared identifier by identifier. Digits-only identifiers are compared as
   numbers and are before any other identifier. Other identifiers are compared as ASCII text.
   When all shared identifiers are equal, the pre-release with fewer identifiers is first.
4. A version without a build time is before one with a build time. Build times are compared as
   times.

Two versions that are equal in this order are the same version.

**Text.** The text form writes the build time only when there is one. Parsing accepts exactly what
is written.

### Platforms

- **An operating system** is `linux`, `darwin` or `all`.
- **An architecture** is `x8664`, `arm64` or `all`.
- **A platform** is `os-arch`. Six pairs are platforms: `linux-x8664`, `linux-arm64`, `linux-all`,
  `darwin-arm64`, `darwin-all` and `all-all`.
  - **`darwin-x8664` is not:** there are no packages for Macs with Intel processors, and no such
    host.
  - **`all-x8664` and `all-arm64` are not:** what is built for a processor is built for an
    operating system too, so nothing is for one architecture and every operating system.
  - A pair that is no platform is `invalid-platform` wherever it is written, and so is a header
    whose `os` and `arch` are such a pair.
- **A host** is a platform with neither part `all`.
- **A package for platform P runs on host H** when P's operating system is `all` or H's, and P's
  architecture is `all` or H's.
- **The platforms a host accepts,** most specific first: `os-arch`, `os-all`, `all-all`.

### Requirements

A requirement is what a package says about another package.

| Field | Is |
|---|---|
| `name` | a package name, with its publisher |
| `method` | `depends`, `conflicts` or `provides` |
| `operator` | `ANY`, `EQ`, `EXQ`, `GTE` or `LTE` |
| `version` | a version; absent for `ANY`, present for the others |

Whether a version `v` meets a requirement with version `r`:

| Operator | Met when | `r` must |
|---|---|---|
| `ANY` | always | be absent |
| `EXQ` | `v` and `r` are the same build: same release and same build time | have a build time |
| `EQ` | without a build time in `r`: the same release. With one: the same build | |
| `GTE` | without a build time in `r`: the release of `v` is `r`'s or later. With one: `v` is `r` or later, by release and then build time | |
| `LTE` | without a build time in `r`: the release of `v` is `r`'s or earlier. With one: `v` is `r` or earlier, by release and then build time | |

A requirement version without a build time stands for every build of that release.

**Provides.** A `provides` requirement says the package stands in for another name: a virtual name
that several packages can each be, or a name the package used to have.

- **It names a package of the same publisher.** A publisher speaks for its own names and nobody
  else's, so a package cannot make itself a stand-in for another publisher's.
- **Its operator is `ANY` or `EQ`.** With `ANY` the package stands in for the name and no version
  of it. With `EQ` it stands in for one release of it, and the version has no build time.

**A request** is what a person types: a reference, optionally followed by `@` and a version.
Without a version it means any version; with a version without a build time, that release (`EQ`);
with a build time, that build (`EXQ`).

### Paths, owners and modes

- **A path** names a place inside a tree. It is relative, with components separated by `/`.
  - It is not empty and is at most 4096 bytes.
  - No component is empty, `.` or `..`. So it has no leading, trailing or doubled `/`.
  - It has no control character.
- **An owner or a group** is a user or group name: 1 to 255 bytes, with no control character, `/`
  or `:`.
- **A mode** is four octal digits, like `0755`. The first digit holds the set-user-id, set-group-id
  and sticky bits.
- **A symlink target** is 1 to 4096 bytes with no control character. It is not checked further: it
  may be absolute, and may lead out of the tree.
- **A template's name** is 1 to 64 characters, each an ASCII letter, a digit, `-`, `_` or `.`.
  Another is `invalid-action`.

### Actions

An action is one thing a package contains.

| Type | Fields, in order |
|---|---|
| `Dir` | `path`, `owner`, `group`, `mode` |
| `File` | `path`, `owner`, `group`, `mode`, `digest`, `offset`, `csize`, `size` |
| `SymLink` | `path`, `owner`, `group`, `target` |
| `Template` | `path`, `owner`, `group`, `mode`, `name`, `source` |
| `Signature` | `v`, `alg`, `key_id`, `signed_at`, `header`, `manifest` |

- **`digest`** is the digest of the file's contents, in opki's form: `sha512:` and 128 lowercase hex
  characters. An empty file has the digest of no bytes.
- **`offset`, `csize` and `size`** are where the file's contents sit in the package's payload, how
  many bytes they take there, and how many bytes the file has. Each is a whole number that fits in
  64 bits unsigned.
- **A `Template`** is a file that is written when a tree is configured, and not when the package
  is installed. Its `path` is where what is written goes, with that `owner`, `group` and `mode`.
  Its `name` is what the template is called, and its `source` is the path of the file of the
  same package that is the template. It has nothing in the payload. A template is named
  `.otpl`, as `share/app/server.conf.otpl` is, which writes `etc/app/server.conf`: that is how
  they are named, and no rule holds a source to it.
- **The fields of a `Signature`** are described under Signatures.
- **A type that is none of these is `invalid-action`.** So an implementation that does not know
  a `Template` refuses a package that has one, and does not pass it over. The format version is
  1 with and without one.

### Headers

A header describes a package without its contents.

| Field | Is | Required |
|---|---|---|
| `v` | the format version: the number 1 | yes |
| `name` | the name, without the publisher | yes |
| `version` | a version with a build time | yes |
| `publisher` | the publisher | yes |
| `originator` | who wrote the software, if not the publisher: 1 to 255 characters, none of them control characters | no |
| `license` | 1 to 255 characters, none of them control characters | no |
| `arch` | an architecture | yes |
| `os` | an operating system | yes |
| `summary` | one line: at most 255 characters, none of them control characters | yes; may be empty |
| `description` | at most 65535 characters. Newlines (U+000A) and tabs (U+0009) are allowed; no other control character is | yes; may be empty |
| `requirements` | a list of at most 256 requirements | yes; may be empty |
| `metadata` | a map from a namespace to a map from a key to a value, all strings | yes; may be empty |

- **The format version** says how the rest is to be read. It is `v` in a header and in a manifest,
  and it is 1.
- **Metadata** has at most 64 namespaces, and a namespace at most 64 keys. A namespace and a key
  are each 1 to 255 characters, and a value at most 1024, none of them control characters.
- No two requirements are the same in name, method, operator and version.
- A package does not depend on or conflict with its own name. It may provide it.
- A package provides only names of its own publisher.

### Manifests

A manifest is a header and a list of actions.

- **Paths are unique.** No two of the `Dir`, `File`, `SymLink` and `Template` actions have the
  same path. A template's path is the one it is written to.
- **Paths nest only under directories.** When one action's path is a prefix of another's, ending at
  a `/`, the first is a `Dir`. A package cannot put a file beneath one of its own files or symlinks,
  nor beneath what a template writes.
- **A template is a file of the package.** The `source` of a `Template` is the path of a `File`
  of the same manifest. So it is not the template's own path, nor a directory, a symlink or what
  another template writes. One file may be the source of more than one template.
- **A template's name is its own.** No two `Template` actions have the same name.
- **One signature per key.** No two `Signature` actions have the same key id.
- **Actions have one order:** the `Dir`, `File`, `SymLink` and `Template` actions by path,
  compared as bytes, followed by the `Signature` actions by key id.

### JSON

Headers and manifests are JSON, and their signatures are made over JSON, so there is exactly one
way to write each.

**Writing.**

- No whitespace between tokens.
- An object's fields are in the order of the tables above. A manifest is the header's fields
  followed by `actions`. An action starts with `type`. A requirement is `name`, `method`,
  `operator`, `version`.
- A field that is absent is left out: `originator`, `license`, and a requirement's `version`.
  Nothing is written as `null`.
- `requirements` and `actions` are always arrays, and `metadata` always an object, even when
  empty.
- `metadata` and each of its namespaces are written with their keys in order, compared as bytes of
  UTF-8.
- Requirements are in order of publisher, then name, each compared as bytes; then method
  (`depends`, `conflicts`, `provides`); then operator (`ANY`, `EQ`, `EXQ`, `GTE`, `LTE`); then
  version, in the order of versions.
- Numbers are decimal digits with no sign, fraction, exponent or leading zero.
- Strings are UTF-8. Inside a string, `"` is written `\"`, `\` is written `\\`, and the control
  characters below U+0020 are written `\b`, `\f`, `\n`, `\r` and `\t` where JSON has those, and
  otherwise as `\u00` and two lowercase hex digits. Every other character is written as itself.

**Reading.** Reading accepts any JSON that says the same thing, and rejects the rest:

- The text is UTF-8 and one JSON value, with nothing after it but whitespace.
- Values nest at most 16 deep.
- Fields may be in any order and whitespace is allowed.
- A field name is matched exactly. An unknown field, a missing required field, a field given
  twice, or a `null` is rejected.
- `v` is looked at first. When it is a number other than 1 the text is `unsupported-version`,
  whatever else it holds: a later version may have fields this one does not know.
- A number is read only in the form it is written in.
- A string escape for half of a surrogate pair is rejected.
- Requirements and actions may be in any order. They are put in their one order on reading.
- Every rule of the model is checked.

What is read and written again is therefore always the one form, whatever form it arrived in.

### Signatures

A package is signed by its publisher with opki. A `Signature` action holds two opki envelopes made
with the same key at the same time:

- **The header envelope** signs the header: the digest of the header written as JSON.
- **The manifest envelope** signs the whole package description: the digest of the manifest written
  as JSON without its `Signature` actions.

The action states what the two envelopes share once, and what differs under `header` and
`manifest`:

| Field | Is |
|---|---|
| `v` | the envelope version, a number |
| `alg` | the algorithm of the key |
| `key_id` | the key that signed |
| `signed_at` | when it signed |
| `header` | an object with `digest` and `sig`, in that order: the header envelope's |
| `manifest` | an object with `digest` and `sig`, in that order: the manifest envelope's |

Each field is written as opki writes it in an envelope. An envelope is the four shared fields with
the `digest` and `sig` of one part, so either can be put back together and checked with opki alone.

The digests are kept, though a verifier works them out again. They say what was signed to someone
who does not have the package yet, they name an exact header or manifest, and they let a changed
package be told from a bad signature.

The header has its own signature so that it can be trusted on its own, wherever it is found: in a
repository's listing, before the package is fetched. The manifest's signature covers the header
too, and every file through its digest.

**Verifying** takes the publisher's trust snapshot from opki and a clock, and checks each
`Signature` action in order:

1. The action's envelope is verified with opki against the digest and the header's `publisher`.
   For a manifest this is the manifest envelope; for a header alone, the header envelope.
2. For a manifest, the header envelope is verified the same way.

The first action that passes makes the package verified. A package with no `Signature` action is
`no-signature`. When every action fails it is `no-valid-signature`, and the reason each failed is
kept beside it.

Because the publisher is the one the header names, a signature only ever shows that the named
publisher made the package. Whether to accept that publisher is the caller's question.

### Errors

Every failure has a code, shared with the Go implementation.

| Code | When |
|---|---|
| `invalid-name` | a package name, short name, reference or id is not one |
| `invalid-version` | a version is not one |
| `invalid-platform` | an operating system, architecture or platform is not one |
| `invalid-requirement` | a requirement or request breaks its rules |
| `invalid-path` | a path or symlink target breaks its rules |
| `invalid-mode` | a mode is not four octal digits |
| `invalid-owner` | an owner or group breaks its rules |
| `invalid-header` | a header field breaks its rules |
| `invalid-action` | an action breaks its rules, or its type is not known |
| `invalid-manifest` | the actions together break the manifest's rules |
| `invalid-json` | the text is not JSON of the expected shape |
| `unsupported-version` | a header, manifest or archive is of a format version other than 1 |
| `no-signature` | there is no signature to verify |
| `no-valid-signature` | no signature verified |
| `invalid-archive` | a file is not an archive, or breaks the format's rules |
| `unsupported-compression` | an archive's compression is other than 1 |
| `contents-mismatch` | the payload does not hold what the manifest says a file is |
| `no-such-file` | a file was asked for at a path where the package has none |
| `invalid-source` | what a package is to be built from, or extracted to, cannot be used |
| `invalid-opkgfile` | an Opkgfile evaluated, and is not the shape of one |
| `invalid-template` | a template is malformed (for example, an unclosed tag) |
| `pkl` | an Opkgfile, Treefile, or template could not be evaluated |
| `io` | reading or writing failed |
| `not-installed` | a package that is to be removed or updated is not installed |
| `frozen` | a package that is to be removed is frozen |
| `unsolvable` | what is asked for cannot be had: no set of packages meets it |
| `too-hard` | the search for a set of packages was stopped at its limit |
| `invalid-channel` | a channel's name breaks a rule, or no channel is named where one is needed |
| `invalid-metadata` | a file is not a repository's metadata, or a row of it breaks a rule |
| `not-of-repository` | a package is another publisher's, or for another platform, than the repository's metadata it is put in |
| `no-such-package` | a repository's metadata does not have a package that is named |
| `no-such-repository` | there is no repository where one is looked for: no `.ops` file |
| `yanked` | a package is published under the name and version of one that was yanked |
| `conflict` | a package is published under the name and version of another that is not the same |
| `invalid-repository` | where a repository is said to be is not somewhere one can be |
| `access-denied` | a store refused what was asked of it: there is no credential, or not one that may |
| `invalid-transaction-id` | text is not the id of a transaction |
| `clash` | two packages would have one path in a tree |
| `read-only` | a tree that was opened to read is to be changed |
| `repository-exists` | a repository is in a tree's trust list already |
| `no-such-owner` | a package names a user or a group that the machine does not have |
| `in-the-way` | what is in a tree where a package's file is to go cannot be replaced |
| `unfinished-transaction` | a tree has a transaction that did not finish, and is not changed until it is finished or abandoned |
| `no-such-transaction` | a tree has no transaction of an id |
| `invalid-transaction` | something is asked of a transaction that it cannot do as it stands |
| `not-reversible` | a transaction cannot be reversed as the tree stands |
| `ambiguous` | a name without a publisher is the name of more than one package, and nothing chose |
| `invalid-request` | what was asked for cannot be asked of what it was asked of |
| `invalid-treefile` | a Treefile evaluated, and is not the shape of one |
| `no-trust` | a tree whose security is `offline` has no trust snapshot of a publisher |
| `trust-lookup` | a publisher's trust could not be looked up |
| `invalid-key` | a key and a certificate do not go together or the certificate is not a signer's, or a key store is not one, or others can read it |
| `key-exists` | the key store has a key for a publisher already |
| `no-such-key` | the key store has no key for a publisher |
| `privileged` | a tree that root owns is to be changed by a user who is not root |
| `not-owner` | a tree is to be changed by a user who does not own it |
| `no-tree` | there is no tree to act on: none is current, and none was named |
| `no-intent` | no Treefile was given, and the tree has no intent to apply again |
| `not-replayable` | a Treefile a tree's intent is from cannot be evaluated again from what the tree has of it |
| `no-such-tree` | the registry has no tree of a name, or at a path |
| `tree-exists` | a tree is registered under a name, or at a path, already, or there is one where one is to be made |
| `invalid-tree` | a directory is not a tree, or a registry is not one |
| `busy` | a repository was changed by others each time a change to it was tried |
| `database` | a database could not be read or written |

A name's publisher, a digest and an envelope are opki's, and a failure in one of them has opki's
code: `invalid-domain`, `invalid-digest`, `envelope` and so on.

A store is ostore's, and a failure of one has ostore's code: `invalid-store`, `no-credentials`,
`access-denied`, `unsupported`, `io` and so on. They are listed under Errors in
[ostore's Design.md](https://github.com/platform-engineering-labs/ostore/blob/main/Design.md).

## Archives

A package is one file, an archive, with the extension `.opkg`. It holds the manifest and the
contents of the manifest's files. This is format version 1; nothing reads the format the Go
`orbital` wrote before it.

**An archive's name** is `<name>@<version>-<os>-<arch>.opkg`, as in
`formae@1.2.3_20261221T093000Z-darwin-arm64.opkg`. The name is for people and for repositories:
nothing that reads an archive trusts it.

### Layout

An archive is three parts, one after the other, with nothing before, between or after them.

| Part | Is |
|---|---|
| preamble | 16 bytes |
| manifest | the manifest as JSON, compressed |
| payload | the contents of each file, each compressed on its own |

**The preamble:**

| Bytes | Is |
|---|---|
| 0 to 3 | `OPKG`: 0x4F 0x50 0x4B 0x47 |
| 4 | the format version: 1 |
| 5 | the compression: 1, Zstandard |
| 6 and 7 | reserved: zero |
| 8 to 11 | how many bytes the manifest takes in the archive, as an unsigned 32-bit number, least significant byte first |
| 12 to 15 | how many bytes the manifest is as JSON, written the same way |

- **The format version is judged first.** An archive of another version is `unsupported-version`,
  whatever else about it is unknown, so that a client can tell a newer format from a broken file.
  Then the compression, then the reserved bytes.
- **The format version of the archive and of the manifest in it are the same number.**

**The manifest** is the bytes after the preamble, as many as the preamble says.

- They are Zstandard data that decompresses to exactly the size the preamble gives, which is at
  most 64 MiB (67108864 bytes).
- The result is the manifest in its one form: reading it by the rules above and writing it again
  gives the same bytes. A manifest with other whitespace, or with its actions in another order, is
  refused. So a package has one manifest, and a signature over it is over what is in the archive.

**The payload** is everything after the manifest.

- **It holds the files' contents in the order of the manifest,** which is the order of their paths.
  The first file's `offset` is 0, each next file's is the one before plus its `csize`, and the last
  ends where the archive ends. So no two files share contents, and there is no byte in an archive
  that the manifest does not account for.
- **An empty file takes no bytes:** its `size` and its `csize` are both 0. Every other file has a
  `csize` above 0.
- **A file's contents** are the `csize` bytes at its `offset`: Zstandard data, in one frame or
  several, that decompresses to exactly `size` bytes whose digest is `digest`. An empty file has
  the digest of no bytes.
- **A reader gives the decompressor a window of at most 2^23 bytes** (8 MiB) and refuses data
  that asks for more, so an archive cannot make its reader hold more than that for a file it
  reads. A writer stays within it: it compresses at levels 1 to 19, none of which uses a larger
  window, and takes a higher level that is asked for as 19.

How well an archive is compressed is the writer's business. Two writers, or one at two levels, make
different archives of the same package, and both are read the same.

- **The same writer gives the same archive** for the same header and contents, however many
  files it compresses at once.
- **Another writer, or another version of its compressor, may not.** The compressed bytes differ,
  and with them each file's `offset` and `csize`, which are in the manifest and so under its
  signatures. The two archives are then two artifacts, each signed on its own.
- **Whether two archives hold the same package** is told from their manifests without those two
  fields: the header, and each path with its owner, group, mode and, for a file, its `size` and
  `digest`, which is of the contents as they are before they are compressed.

**What the layout is for, and what may change in it:**

- **Any one file is read without reading the others.** That is the point of the format: the
  manifest says where each file's contents are, and each is compressed on its own, so a reader
  goes straight to the one it wants.
- **An archive can also be read from front to back, without going back.** Everything a reader
  needs to know about what follows comes before it: the lengths in the preamble, then the
  manifest, then the files in the order the manifest gives them. Nothing comes after the payload,
  and nothing ever will: no index and no trailer.
- **What changes, changes in the manifest.** A later format says more, or says it otherwise, in
  the manifest's own encoding, under a new format version. The three parts, their order and the
  payload stay as they are.

### Reading

**Opening** an archive reads the preamble and the manifest and checks the layout of the payload
against the manifest. It reads no file's contents and verifies no signature. Everything under
Layout is checked then, except that a file's contents are what the manifest says.

**Reading a file** decompresses its contents and checks them against `size` and `digest`. A
mismatch is `contents-mismatch`: the data is damaged or is not Zstandard, needs too large a window,
comes to more or fewer bytes than `size`, or has another digest. The check is made as the contents
are produced, so a caller that writes them somewhere must discard what it wrote when the read
fails.

**Verifying a package** is verifying its manifest, as under Signatures. That shows who made the
manifest. Since the manifest holds the digest of every file, checking each file's contents then
shows the publisher made those too.

### Signing

Signing an archive adds a `Signature` action to its manifest and writes the archive again: a new
preamble and manifest, followed by the payload unchanged. Offsets count from the start of the
payload, so they stay as they are.

### Extracting

Extracting writes a package's directories, files and symlinks beneath a directory, to look at
them. Installing a package into a tree is another thing, described with trees.

- **The destination does not exist yet, or is an empty directory.** Otherwise it is
  `invalid-source`.
- **Nothing is written outside it.** A path is relative and has no `..`, nothing in a manifest
  lies beneath one of its own symlinks, and the destination starts empty.
- **Every file is checked** against its size and digest as it is written.
- **Modes are applied without the set-user-id, set-group-id and sticky bits,** and owners and
  groups are not applied: everything belongs to whoever extracts.
- **A directory the manifest does not list,** but which a listed path lies in, is made with the
  mode the system gives a new directory.
- **A directory's mode is set after its contents are written,** so that one without write
  permission still receives them.
- **Nothing is written for a template,** and no directory is made for one: extracting configures
  nothing. The file it is made from is written, as every file is.
- No signature is verified by extracting. That is the caller's step.

## Building

A package is built from a directory, which holds what the package installs, and from what its
author states about it.

- **Everything under the directory goes in:** directories, regular files and symlinks. A symlink
  goes in as a symlink and is not followed. Anything else, such as a socket or a device, is
  `invalid-source`, as is a name that is not UTF-8.
- **A mode comes from the directory:** the nine permission bits the thing has there. The
  set-user-id, set-group-id and sticky bits are never taken from the directory. They come only
  from an action that states them.
- **An owner and a group come from the build's defaults,** which are `root` and `root` unless the
  builder is given others. They are never the user who runs the build: that name means nothing
  where the package is installed.
- **What the author declares overrides what is found** at the same path. A declared action may
  leave out its owner, group or mode, and each is then filled in as above.
  - A declared directory need not be in the directory the package is built from. Its mode is then
    `0755` unless stated.
  - A declared symlink need not be there either. Its target is stated.
  - A declared file must be there, as a regular file: that is where its contents come from.
  - A declared template has nothing there: its path is written when a tree is configured, and
    anything at it in the directory is `invalid-source`. Its mode is `0644` unless stated.
  - A template's source is a file the package has, declared or found. One that is not, in a
    build restricted to what is declared too, is `invalid-manifest`, and so are two templates of
    one name. Both are said before anything is compressed.
  - A path is declared once.
- **Restricted to what is declared,** a build leaves out everything else under the directory.
- **The version's build time** is given to the build. Nothing in a package is read from a clock
  by the code that builds it.
- **A build is unsigned.** Signing is a separate step, so that the key need not be where the build
  is.

Building the same directory twice with the same implementation gives the same archive, byte for
byte. Two implementations give archives that differ in how the contents are compressed.

### Opkgfiles

An author states what a package is in an Opkgfile, a file of that name written in
[Pkl](https://pkl-lang.org). It amends a schema that Orbital carries and serves under the
`orbital:` scheme, and it is evaluated in process: building needs no `pkl` to be installed.

```pkl
amends "orbital:/opkg.pkl"

import "pkl:semver"
import "orbital:/action.pkl"

name = "formae"
version = semver.Version(read("env:VERSION"))
publisher = "platform.engineering"
summary = "Infrastructure as code"

requirements {
  new { name = "pkl"; method = "depends" }
}

actions {
  new action.File { path = "bin/formae"; mode = 0o755 }
}
```

**The schema** is four modules: `orbital:/opkg.pkl`, `orbital:/action.pkl`,
`orbital:/requirement.pkl` and `orbital:/platform.pkl`. They are in `schema/`.

| Property | Is | Left out |
|---|---|---|
| `name` | the name, without the publisher | refused |
| `version` | a `semver.Version` | refused |
| `publisher` | the publisher | refused |
| `originator`, `license` | as in a header | absent |
| `os`, `arch` | the platform | what the package is built for |
| `summary`, `description` | as in a header | empty |
| `requirements` | a listing of requirements | none |
| `metadata` | a mapping of mappings of strings | none |
| `actions` | a listing of `Dir`, `File`, `SymLink` and `Template` actions | none |

- **The version is a semver value,** not text, and has no build time: the build adds it. A version
  with build metadata (`1.2.3+5`) is `invalid-version`, as everywhere.
- **A requirement's `name`** is `publisher/name`, or a name alone for a package of the Opkgfile's
  own publisher. Its `operator` is `ANY` when left out.
- **An action's `mode`** is a number from 0 to `0o7777`, which is how Pkl writes octal.
- **A `Template`** states its `path`, its `name` and its `source`, and may state its `owner`,
  `group` and `mode`. Its text is not said in the Opkgfile: it is the file at `source`.
- **What it is evaluated with** is given by the caller: the platform the package is built for,
  read as `prop:os` and `prop:arch`, and an environment, read as `env:NAME`. A build is given the
  environment it runs in, which is where its version and metadata are usually found: `Options::new`
  takes it. A caller that states an environment gives exactly that one.
- **It may import files beside it, and read them.** It cannot fetch anything: an import names
  the schema, one of Pkl's own modules or a file, and `read` names a file, `env:` or `prop:`.
  That is stated to the evaluator, and does not rest on how the evaluator is built.

**Every rule is checked on what the Opkgfile evaluates to,** whatever Pkl has already checked. The
schema gives defaults and catches a mistake early, and is not what validity rests on.

- An Opkgfile that Pkl cannot evaluate is `pkl`: it is not Pkl, breaks the schema's types, leaves
  out the name, version or publisher, or reads something that is not there.
- One that evaluates to something that is not the shape of an Opkgfile is `invalid-opkgfile`.
- One that evaluates and breaks a rule of the model has that rule's code: `invalid-name`,
  `invalid-header` and so on.

The two implementations evaluate Pkl with different evaluators, and the vectors in
`opkgfiles.json` hold them to the same result for each case.

## Solving

Solving decides which packages a tree is to hold: given what is installed, what there is to
install and what is asked for, it says what to install and what to remove. It is done with
[osat](https://github.com/platform-engineering-labs/osat), which gives one answer, the best in an
order that is laid out here. The same input gives the same answer in both implementations, and the
vectors in `solve.json` hold them to it.

### What goes in

- **A host:** the platform of the machine.
- **A pool:** the packages there are, as headers, each with a priority: the place of the
  repository it is from among the ones that are used, where 0 is the first. A header whose
  platform does not run on the host is left out. There is one header for an id:
  - of two for the same id, the one of the repository that comes first;
  - of two of the same priority, the one whose platform the host takes first: `os-arch` before
    `os-all` before `all-all`;
  - of two that are the same in both, the one given first.
- **What is installed:** headers, each with whether it is frozen and whether it was asked for, as
  opposed to brought in by something that needs it. No two have the same name.
- **Jobs,** in the order they are asked for:

  | Job | Asks |
  |---|---|
  | `install` | for a package that meets a requirement: a name, and any version, a release or a build |
  | `remove` | that no version of a name is installed. It may say to take what needs it too |
  | `update` | that an installed name be as new as it can |
  | `upgrade` | that every installed name be as new as it can |

- **A policy:** `updated` or `installed`. It says which candidate of a name is the best one.
- **A limit** on the search, in decisions.
- **Whether only what is asked for is to be there,** which it is not unless it is said. With it,
  the tree is to have what the jobs ask for and what that needs, and nothing more.

### Candidates, and what meets a requirement

- **An installed package is a candidate,** and its header stands for its id whatever the pool has
  under that id. Its priority is the one the pool has for its id. An installed package that the
  pool does not have is of no repository, and comes after every one.
- **A candidate meets a requirement** on the name N when one of these holds:
  - its name is N, and its version meets the requirement;
  - it provides N with `ANY`, and the requirement's operator is `ANY`;
  - it provides N with `EQ` and a release, and that release meets the requirement.
- **The names that matter** are found from the jobs and from what is installed:
  - the name of every `install`, `remove` and `update` job, and of every installed package;
  - the name of every candidate that meets the requirement of an `install` job;
  - for a candidate of a name that matters, the name of each of its `depends` requirements, and
    the name of every candidate that meets one;
  - and so on, until no name is added.
- **The candidates** from here on are the candidates of those names. Whatever else the pool holds
  takes no part: nothing can need it.
- **Candidates are in order** by name, and then from the oldest version to the newest.

### Before the search

The jobs are looked at in order, and the first thing wrong is the error.

- `remove` or `update` of a name that is not installed is `not-installed`.
- `remove` of a frozen package is `frozen`.
- **A `remove` that takes what needs it** removes more names. An installed package is taken when
  it has a `depends` requirement that no installed package meets but ones that are removed. That
  is found again with each package taken, until none is added. One of them that is frozen is
  `frozen`.

### The clauses

There is a variable for each candidate: true when the package is in the tree afterwards. The
clauses are these, in this order. Each has a reason, which is what an explanation is made of.

| | Clause | Reason |
|---|---|---|
| 1 | For each job, in order. `install`: one of the candidates that meet the requirement, in candidate order. `remove`: for each name it removes by name, and each candidate of the name, not that candidate. | `job` and the job's place, from 0 |
| 2 | For each frozen installed package, by name: that package. | `frozen` and its id |
| 3 | For each installed name that no job removes, by name: one of the candidates of that name. | `installed` and the name |
| 4 | For each candidate in order, and each of its requirements in the order of its header. `depends`: not the candidate, or one of the candidates that meet the requirement. `conflicts`: for each other candidate that meets it, not both. | `depends` with the id and the requirement; `conflicts` with the two ids |
| 5 | For each name by name, and each two of its candidates, the older first: not both. | `one-version` and the two ids |

- **Where only what is asked for is to be there, clause 3 is left out.** What is installed does
  not stay because it is installed: it stays where something needs it, at the version the policy
  says, and otherwise it is removed, since every candidate is preferred absent. What is
  installed does not stand in the way of what is asked for either. A frozen package stays, with
  what it needs, by clause 2.
- **A package stays unless it is removed.** Clause 3 keeps an installed name in the tree, at
  some version. So installing a package that conflicts with an installed one has no solution,
  and neither does removing one that another needs: the explanation says which. Removing the
  other in the same request is how to have it.
- **A frozen package stays as it is.** It meets a requirement only if it does meet it, and a
  request for another version of it has no solution.
- **A package's own `provides` is not what it conflicts with.** A package may provide a name and
  conflict with it, which keeps it apart from every other package of that name.
- **A tree has one version of a name.** Two packages that provide the same name may both be in it.

### Which answer is best

Names are ranked, and the candidates of each name are ranked. The answer is the one that is best
for the first name, then best for the second among those, and so on.

**The names,** each ranked where it first comes up:

1. For each job, in order. `install`: the names its requirement brings up. `update`: its name.
   `upgrade`: every installed name that was asked for, by name.
2. Every installed name that was asked for, by name.
3. For each ranked name in turn, these included: for each of its candidates from the newest to
   the oldest, and each `depends` requirement in the order of the header, the names the
   requirement brings up.
4. Every name that is left, by name.

**The names a requirement brings up** are the names of the other candidates that meet it, from
the last by name to the first, and then its own name. Of the names that can meet a requirement,
the one ranked last is the one chosen, because those ranked before it are avoided first. So a
requirement is met by a package of its own name before one that provides the name, and of those
that provide it, by the first by name.

**The candidates of a name,** by the policy:

- `updated`: one of a repository that comes first is better, and of those of one repository a
  newer version.
- **What is older than the installed package of the name is worse than all that is not,** under
  either policy, the installed package among what is not. Among themselves the older ones are as
  for `updated`. So nothing moves a package back to an older version but a job that names that
  version.
- **Of what is not older, only the first repository that has the name is better than the
  installed package,** under either policy. The installed package comes next, before what a
  later repository has, however new. Where the installed package is of that first repository,
  the order is as for `updated`.
- `installed`: the installed version is best, and the rest are as for `updated`. For the name of
  an `update` job, and for every name when there is an `upgrade` job, all are as for `updated`.

So the repositories are an order of preference, and not a filter. A package of the first
repository is chosen before a newer one of the second, and the second's is chosen when the
first's cannot be installed. A repository that is put first holds its versions against newer ones
elsewhere, which is how a version is held back or a build of one's own put in the place of
another. A package that is installed from a later repository is not given up for an older one
of the first. Nor is it given up for a newer one of a later repository: where the first
repository that has the name has nothing newer than the installed package, the package stays,
and a later repository's newer one is chosen only when something needs it. An installed
package that no repository has any more stays where all the first repository that has its name
has is older, and gives
way under `updated` to a repository's package that is newer, unless it is frozen.

**What is given to osat** is, for each name in rank order, each of its candidates from the worst
to the best, preferred absent. So a package is in the answer only if something needs it, and the
one that is there is the best that can be.

### What comes out

- **A solution** is the packages to install and the packages to remove, each by id and in order.
  A candidate that is true and not installed is installed. One that is installed and false is
  removed. A newer version of a name in place of an older one is one of each.
- **When there is none,** the error is `unsolvable`, with the reasons of the clauses osat gives
  as its core, in clause order. Left out, any one of them would let the rest be met, unless the
  search that would show it was stopped at the limit: then the error says the reasons may be more
  than are needed.
- **When the search is stopped at the limit,** the error is `too-hard`.

A reason is written in one form:

| Reason | Written |
|---|---|
| a job | `job 0` |
| a frozen package | `frozen platform.engineering/formae@1.2.3_20261221T093000Z` |
| an installed name | `installed platform.engineering/formae` |
| a dependency | `depends ` the id, ` on ` and the requirement's name, operator and version: `depends a.example/app@1.0.0_20261221T093000Z on a.example/lib GTE 2.0.0` |
| a conflict | `conflicts ` the id, ` with ` and the other id |
| one version of a name | `one-version ` and the two ids, the older first |

## Repositories

A repository is where a publisher keeps packages for others to install. It holds the packages of
one publisher, and says which of them are in which channel.

This section has the rules for what a repository holds and for how it is changed and read. What
it is kept in is a store, and stores are
[ostore](https://github.com/platform-engineering-labs/ostore)'s: see Stores.

### Names and layout

- **A repository's name** is `publisher/reponame`. The repository name follows the rules of a
  package's name.
- **A repository holds its publisher's packages only.** A package of another publisher is
  `not-of-repository`.
- **A repository's root** is where its URI says, and the URI ends in `/<publisher>/<reponame>`.
  The root holds an empty file, `.ops`, which says that a repository is there. Where there is
  none, there is no repository: reading or publishing is `no-such-repository`.
- **Initializing a repository** creates its root and the `.ops` marker file in an empty store.
  Nothing is deleted to create one (see "Changing a repository").
- **A repository is kept by platform.** Under its root there is a directory for each platform it
  has packages for, named as the platform is written: `linux-arm64`, `all-all`. In it are:
  - `metadata.db.zst`: the metadata of that platform, compressed with zstd.
  - the packages of that platform, each as `<name>@<version>-<os>-<arch>.opkg`, with the version
    in full: `formae@1.2.3_20261221T093000Z-linux-arm64.opkg`.
- **The platforms are apart** so that publishing for one does not wait on publishing for another.
  Nothing takes the platform from the machine it runs on: what reads or writes a repository is
  told the platform.

### Where a repository is, and how one is named

- **A repository's address** is a URI whose path ends in `/<publisher>/<reponame>`. A `/` at its
  end is left off. The publisher is any valid domain, as it is everywhere: `localhost` is one.
  So a path that only happens to end in two words, like `/repos/main`, reads as the address of
  the repository `repos/main`, and fails when no trust is found for `repos`.
- **An address is the URL of the store the repository is kept in,** and what the URL of a store
  may be is ostore's to say: see Where a store is in
  [ostore's Design.md](https://github.com/platform-engineering-labs/ostore/blob/main/Design.md),
  and its vectors in `urls.json`. Its scheme says what the repository is kept in: `file://` a
  directory, `https://` a server, which is read, `s3://` a bucket of S3, `gs://` a bucket of
  Google Cloud Storage, and `az://` a container of Azure Blob Storage, after the storage
  account it is in. What ostore refuses as the URL of a store is `invalid-repository` as an
  address: another scheme, no host or bucket, a user, a query, a fragment, and the rest. A URI
  that has a user in it is not written back in the error, since the user may be a secret.
- **What a repository adds to that,** each of which is `invalid-repository`:
  - An address is a URI, with `://` in it. A path alone, which names a directory to ostore, is
    not an address: a directory is written `file://`.
  - Its path ends in a publisher and a name. An empty part is not left out to find them:
    `s3://bucket/a.example//main` is not an address.
  - The container of an `az://` address is neither the publisher nor the name: the address is
    `az://account/container/…/publisher/reponame`, and `az://account/abc/main` has no
    publisher.
  - `ops://`, a repository server's, cannot be used yet.
- **A storage account and a container are held to their names by an address,** as they are by
  ostore: to what Azure lets them be named. An address that has another is
  `invalid-repository` when it is read, and says what is wrong with the name, so that a
  repository that could never be opened is not added to a tree.
- **A repository is added to a tree by its address or by its shorthand,** `publisher/reponame`.
  What has `://` in it is read as an address, and anything else as a shorthand. A shorthand is
  always those two parts.
- **A shorthand is resolved** by the records the publisher has in DNS, which opki looks up: one
  for each repository, with a name and a URI. The repository is where the record of its name
  says. No record of that name is `no-such-repository`. A record whose URI is not an address, or
  is the address of another publisher's repository or of one with another name, is
  `invalid-repository`: a publisher's records say where its own repositories are, and no others.
- **A shorthand is resolved each time, and not once.** A tree that a repository was added to
  by its shorthand keeps the shorthand, and finds where the repository is again whenever it
  reaches it, so that a publisher moves a repository and every tree follows: see A repository
  that was added by its shorthand, under Trees.

### Channels

- **A channel** is a name for some of the packages of a repository: `stable`, `dev`. Its name
  follows the rules of a package's name. Another is `invalid-channel`.
- **A package is in one or more channels, for its platform.** The same release may be in
  `stable` for one platform and not yet for another.
- **A package is in a repository for as long as it is in a channel.** Taken from its last, it is
  gone from the metadata, and its file is to be deleted.
- **A repository is used with one or more channels,** and what is seen is every package that is in
  any of them. Their order means nothing. There is no way to see every package without naming the
  channels. No channels is `invalid-channel`, when publishing and when reading.
- **A channel that has no package does not exist.** Asking for one is not an error: it has
  nothing in it. What reads a repository can say which of the channels it asked for are not
  there.

### The metadata file

The metadata of one platform is a SQLite database. It is made with the statements in
`sql/metadata.sql`, and has the application id 1330790989 and the user version 1. Another
application id is `invalid-metadata`, and another user version is `unsupported-version`.

| Table | Holds |
|---|---|
| `repository` | one row: the `publisher` and `name` of the repository, and the `os` and `arch` of this file |
| `package` | a row for each package: its `name` without the publisher, its `version` in full, its `header` as JSON, the `signatures` over it, and the `size` of its archive in bytes |
| `channel` | a row for each channel a package is in: the `channel` and the `package`'s row |
| `yanked` | a row for each package that was yanked: its `name` without the publisher and its `version` in full |

- **`header`** is the header written as JSON, as in a manifest.
- **`signatures`** is a JSON array of the package's `Signature` actions, in the order of its
  manifest, each written as in a manifest. There is at least one: a package that is not signed
  is `no-signature` when it is added.
- **A name and version are in the file once.**

**The metadata is not signed, and is not trusted.** What reads it checks every row it uses, and
the file is `invalid-metadata` if a row breaks a rule:

- The `repository` table has one row, with a publisher, a name and a platform that are valid.
- A header is valid, is of the repository's publisher and of the file's platform, and has the
  name and version of its row.
- The signatures are one or more valid `Signature` actions.
- A size is not negative.
- A channel's name is valid, and every package is in a channel.
- A yanked row has a valid name and a version with a build time, and the file does not have that
  package.

A header that passes is then verified with its signatures, as under Signatures, before anything
acts on it. A package that is fetched must carry that header: the header of its manifest, as
JSON, is the same text.

**What is read** is the packages that are in any of the channels asked for, each with the
channels it is in, in order: by name, as text, and then from the oldest version to the newest.
Channels are in the order of their names, as text.

**What was yanked** is read too, by id and in the same order, whatever the channels. It is how a
tree that has a yanked package installed can be told.

### Changing the metadata

Each of these is done to the metadata of one platform, and is done whole or not at all.

- **Adding a package** takes its header, its signatures, the size of its archive and one or more
  channels.
  - The header must be valid, of the repository's publisher and of the file's platform:
    otherwise `not-of-repository`.
  - If the file does not have the package's name and version, it gets the package, in those
    channels.
  - If it has them with the same header, as JSON, the package is put in the channels it is not
    in yet, and nothing else changes: the signatures and the size stay as they were.
  - If it has them with another header, that is `conflict`: a build that is published is not
    replaced by another with its name and version.
  - If a package of that name and version was yanked, that is `yanked`, whatever the header.
- **Putting a package in a channel** names a package by its id. One that the file does not have
  is `no-such-package`. One that is in the channel already stays as it is.
- **Taking a package from a channel** names a package by its id. One that the file does not have
  is `no-such-package`, and one that is not in the channel stays as it is. A package taken from
  its last channel is removed.
- **Yanking a package** takes it from every channel, which removes it, and records that it was
  yanked. The record stays: that name and version are not published again. One that the file
  does not have is `no-such-package`, and so is one that was yanked before. A package that is
  removed another way, by pruning or by being taken from its last channel, leaves no record.
- **Pruning** takes a count. In each channel, for each name, the packages are ordered from the
  newest version to the oldest, and each one after the first `count` is taken from the channel. A
  package that is then in no channel is removed. A count of 0 keeps everything.

Each of them says which packages it removed, by id and in order, so that their files can be
deleted.

### Stores

A repository is kept in a store: a directory, a bucket, or a server that is read. Stores are
[ostore](https://github.com/platform-engineering-labs/ostore)'s, and how each of them behaves is in
[ostore's Design.md](https://github.com/platform-engineering-labs/ostore/blob/main/Design.md):
what a key is, what a store answers, how it says which version of an object it has and writes
one on a condition, what is done with and without credentials, and the rules of a directory, of
a server over HTTPS, and of a bucket of S3, of Azure Blob Storage and of Google Cloud Storage.
None of that is said again here, and a failure of a store has ostore's code.

What is said here is what a repository does with a store.

- **A repository has three kinds of object,** under keys that are the paths above, from the
  repository's root, which is the root of the store:

  | Object | Key | It is written | Its `Cache-Control` |
  |---|---|---|---|
  | the marker | `.ops` | once, empty, when the repository is made | `no-cache` |
  | a platform's metadata | `<platform>/metadata.db.zst` | by each change to the platform, on a condition | `no-cache` |
  | a package's archive | `<platform>/<name>@<version>-<os>-<arch>.opkg` | plainly, and is not changed | `public, max-age=31536000, immutable` |

- **What a repository calls its objects is said in one place:** the marker, a platform's
  metadata, a package's archive for a platform, and the prefix of a platform's keys.
- **Only metadata has a version.** An archive is written once, under a name that has its version
  and build time, and the `.ops` file is empty: neither changes, so both are read and written
  plainly. Archives are streamed, by a read that does no more than that.
- **The version of a platform's metadata** is what the store says it is, and is kept as text
  beside a reader's copy, so that metadata that has not changed is not fetched again.
- **Metadata is written on a condition:** only if there is none, or only if it is still the
  version that was read. What a publisher does when the condition does not hold is under
  Changing a repository.
- **A version that is not said.** A store that does not say which version an object is, as a
  web server that sends no `ETag`, gives the metadata and no version. Such metadata is read each
  time, since nothing says it is as it was. And it is not changed: a store that cannot say
  whether metadata is still what was read cannot write it without losing what another may have
  written, which is `invalid-repository`. A platform that has no metadata yet is written all
  the same, on the condition that there is still none.
- **The `Cache-Control` of each object** is for whatever serves the store, and a repository says
  it of each object it writes: metadata and the `.ops` file are asked for again each time, and
  an archive never changes. A store that keeps none, as a directory, keeps none.
- **A repository is read over HTTPS, and not written.** This is how what is public is read: it
  is published to a directory or a bucket, and served by whatever serves that.
- **A store is used with what the machine has for credentials,** and a repository gives it
  none.
  - A machine with none reads as anybody may. To such a reader a bucket that forbids is a
    bucket with nothing in it, so a repository that is not public is `no-such-repository`.
  - Changing a repository with none is ostore's `no-credentials`, and credentials that cannot
    be used are its `access-denied`.
- **What may be needed:** to read, getting objects and listing them. To publish, also writing
  and deleting objects. What each of those is called in a bucket is in ostore's Design.md.
- **The limits a repository sets** are its own, and are said where they apply: how large
  metadata may be when it is unpacked, under Reading a repository, and how many times a change
  is tried and how long an archive that is not listed is left, under Changing a repository.
  How large a part of an upload is and how long a store is waited for are ostore's.

### Changing a repository

No change locks a repository. Each is made to one platform's metadata like this:

1. The metadata is read, with its version. A platform that has none starts with empty metadata.
2. The change is made to a copy.
3. Whatever archives the change adds are written.
4. The copy is written back on the condition that the store's metadata is still the version that
   was read, or that there is still none.
5. If it was not, the work is done over from step 1. After 5 tries, the change is `busy`.
6. The archives of the packages it removed are not deleted then. They are left unlisted, and
   are deleted once they have been unlisted for a day, by the next change to the platform or by
   collecting garbage.

Every change is made this way by the one piece of code: publishing, and each of the others.
What differs between them is the change made to the copy at step 2 and the archives written
at step 3, and both are done over with the rest.

So a repository always reads as it did before a change or as it does after, and two publishers at
once lose nothing of either. A change that stops part way can leave archives that no metadata
lists, which harm no reader, and which collecting garbage deletes.

- **Why an archive is not deleted with the change that removed it.** A build that is taken out
  can be published again, and whoever does that between the metadata being written and the
  archive being deleted would be left listing a package that has no archive. So:
  - what removes a package leaves its archive, and whoever publishes it again in the meantime
    has an archive that stays;
  - **a publisher writes an archive unless the metadata it read listed the package already.**
    One that is in the store and is not listed is not relied on, whatever its size: it is
    written again, which makes it new;
  - what collects garbage looks at an archive again just before it deletes it, and leaves one
    that was written since.
  - **Yanking is the exception:** what is yanked is not published again, so its archive is
    deleted with the change.
- **A change says what it did to each platform:** whether its metadata was changed, and the
  packages that were removed from it. Metadata may be changed with nothing removed, as when a
  package is taken from one channel and is still in another.
- **Making a repository** writes its marker in a store that has nothing in it, and deletes
  nothing. A store that has a repository is `repository-exists`, and one that has something in
  it and no repository is `invalid-repository`: it is somebody's.
- **Emptying a repository** deletes everything in it, for every platform, and leaves a
  repository with nothing in it. It is asked for apart from making one. A store that has no
  repository is `no-such-repository`, and nothing of it is deleted.

- **Publishing** takes archives, one or more channels and a count to prune to.
  - There must be a repository: otherwise `no-such-repository`.
  - The archives are published by platform, in the order of the platforms' names. For a
    platform, each package is added to the metadata, and then the metadata is pruned.
  - If a package cannot be added, nothing of that platform changes, and no archive of it is
    written.
  - An archive is written unless the metadata listed the package already and the store has an
    archive under its key of the same size.
  - A package that is older than what pruning keeps is added and pruned at once, and its archive
    is not written. It is said to have been removed.
- **Putting a package in a channel, taking it from one, and yanking it** name a package by id, and
  are done for the platforms that are named, or else for every platform that has the package. A
  platform that is named and does not have it is `no-such-package`, and so is a package that no
  platform has.
- **Pruning** is done for the platforms that are named, or else for every platform the repository
  has. A package that is taken from one channel and is still in another is not removed, and the
  metadata is written all the same.
- **Checking** a platform compares its archives with its metadata, and changes nothing. It says
  which archives the metadata does not list, and which packages the metadata lists that have no
  archive, or one of another size.
- **Repairing** makes the metadata say what there is. For the platforms that are named, or else
  for every platform the repository has, each package whose archive the store does not have, or
  has at another size, is taken out of the metadata, and an archive of another size is left for
  collecting garbage.
  It goes one way: an archive that is gone is not looked for, and an archive that no metadata
  lists is not put in, since nothing says which channels it was in. A package taken out this way
  was not yanked: it leaves no record, and can be published again.
- **Collecting garbage** (`gc`) in a platform deletes each archive in its directory that its metadata does not
  list and that was last written before a given time. The time is to be long enough ago that no
  publisher is still at work: an archive is written before the metadata that lists it. Each
  archive is looked at again just before it is deleted, and one that was written since is left.
  Every change to a platform does this of itself, for what was last written more than a day
  before, and a failure to do so is no failure of the change.

### Reading a repository

- **Refreshing** brings the copy of a platform's metadata that a reader keeps up to date, with
  every header in it verified. It takes the publisher's trust and a policy, as verifying does.
  - **Nothing is fetched** when the repository's metadata is still the version of the copy, and
    the trust is the one the copy was verified against. The reader keeps both beside the copy.
    Which trust it is, is a digest of the trust without the times it was fetched and runs out,
    and with its certificates in the order of their keys: the same keys and certificates
    fetched again, in whatever order, are the same trust.
  - **The trust may be made to cover what is fetched.** A publisher's certificates are found a
    key at a time, so a trust may not have those of the keys that signed what a repository
    lists. Whoever refreshes may be told the keys that signed the packages that are to be
    verified, before any is, and give a trust that has more of them. What is fetched is
    verified against that one, and the copy is noted as verified against it. It is not asked
    when nothing is fetched, or when every package was verified before.
  - **Trust that is not fresh,** by the policy, is opki's `trust-expired` or `trust-too-old`, and
    trust of another publisher is `not-of-repository`. Nothing is fetched and the copy stays.
  - **What is fetched is checked** before it takes the place of the copy: it unpacks to no more
    than 1 GiB, it is this repository's and this platform's, and every row keeps the rules. If
    not, it is `invalid-metadata` and the copy stays as it was.
  - **Each header is then verified** with its signatures, as under Signatures. A package whose
    header does not verify is left out of the copy, and the refresh says which and why. The rest
    are kept: one package that cannot be verified does not hide the others.
  - **A package the copy already had,** with the same header and signatures, verified against
    the same trust, is not verified again.
  - **While a package is left out,** every refresh fetches the metadata and tries it again: what
    did not verify may have been dated ahead of a clock that was wrong.
  - If the repository has no metadata for the platform, the copy is deleted. If it has no
    `.ops` either, that is `no-such-repository`.

  So what a reader keeps has only packages whose headers are their publisher's, and nothing that
  uses the copy has to verify one.
- **Fetching a package** takes what the metadata lists and gets its archive. The archive must be
  that package: of the size the metadata says, and with the header it says, as JSON. Another is
  `invalid-archive`, and is not kept. An archive that the reader has already, and that is that
  package, is not fetched again. If the repository has no archive under the package's key, that
  is `no-such-package`.

## Trees

A tree is a directory that packages are installed in, with a record of what is installed and of
the transactions that changed it.

This section has the registry of trees, the user's signing keys, a tree's configuration, how a
tree is opened and the id of a transaction so far. The rest is to be
written as it is built.

### The registry of trees

- **A tree** is a directory with a tree's database at `.ops/state.db`.
- **The registry is the user's.** It is in the user's directory for orbital: `orbital` under
  `XDG_CONFIG_HOME`, or under `.config` in the user's home where that is not set. The directory
  is for its user alone, mode `0700`: it also holds the user's keys. In it are:
  - `trees.db`: a SQLite database made with the statements in `sql/trees.sql`, with the
    application id 1330795602 and the user version 1. It has a row for each tree: a `name`,
    which follows the rules of a package's name, and a `path`.
  - `current`: a symlink to the current tree.
- **The symlink is the one record of which tree is current,** and it is what puts a tree's
  programs in the user's reach: the user has `current/bin`, in that directory, on their `PATH`.
  So making another tree current changes every program the user runs by its name, `ops` among
  them. The current tree is the one in the registry whose path the symlink points at. With no
  symlink, no tree is current. A symlink that points where the registry has no tree is
  `no-such-tree`. The symlink is made under another name and renamed, so that it is never half
  made.
  - **The user is told to put it on their `PATH`** where it is not there: when a tree is made,
    when one is made current, and by `setup.sh`. What is said is the line to add.
    - **A tree for another platform than the machine's is not made current by being made or
      registered,** whether or not a tree is current: what is run by name is the current
      tree's, and its programs, `ops` among them, are not ones this machine runs. That is
      said in the place of the line for the `PATH`, with how it is made current on purpose:
      `tree switch`, which makes current whatever tree it is told, as it always did.
  - **A tree with no `ops` in it can be made current,** and that is said when it is: `ops` is
    then no longer run by its name, and is run by its path to make another tree current.
- **A path is kept as the one path of its directory:** from the root, with symlinks followed. So
  a tree is registered once however its path is written. A path where nothing is, is kept from
  the root as it is written.
- **A name is in the registry once, and so is a path.** Another tree under a name that is taken,
  or the same tree under another name, is `tree-exists`. What is not a tree is not registered:
  `invalid-tree`.
- **A program is in a tree** when its own file, with symlinks followed, is `<root>/bin/<name>`
  and `<root>` is a tree: a directory that only looks like one, with a `bin` and no
  configuration, is not.
- **The tree a command acts on** is found in this order, and the first that there is, is it:
  1. **The one that is named,** to the command or in the environment. It is named by its path,
     or to what manages the registry by its name: what has a `/` in it is a path.
  2. **The tree the program is in.** This needs no registry and no symlink, and is the same
     whoever runs the program: the user, another user, or root.
  3. **The current tree,** for a program that is in no tree: one that was built and not
     installed, or was fetched to set a tree up.
  4. Otherwise that is `no-tree`.

  So the symlink does not say which tree `ops` acts on: it says which `ops` is run, and `ops`
  acts on the tree it is in. They are the same tree where `ops` is run by its name. An `ops`
  that is run by its own path acts on its own tree, whatever tree is current.
  - A name or a path that the registry does not have is `no-such-tree`, though a tree is there.
  - A tree that is gone from its path is `invalid-tree`.
- **The first time the registry is asked for, it adopts the tree the program is in.** Where
  there is no registry and the program is in a tree, one is made with that tree in it, named
  `default`, and it is made the current tree. Where the program is in no tree, no registry is
  made. Acting on the tree a program is in does not ask for the registry, so it adopts nothing.
- **The registry is of who asked.** A tree that root owns is changed by running the program
  again under `sudo`: see below. What is run again does not read the registry of whoever asked,
  nor root's, and writes neither: it is run by the program's own file, so it is in the same
  tree, or it is told the tree.
  - **It is told the tree,** where the program says how a tree is named to it: the tree's
    path is put before what the program was asked, as `ops` says `--tree` and the path. So what
    runs as root is what could have been typed, and it looks for no tree. Where the tree was
    named to the command already, that is passed as it was and nothing is put before it.
  - **What `sudo` runs for somebody** is told from anything else by its being root and by
    `sudo`'s own record of who asked. It asks no registry and writes none: making a tree
    registers nothing, and destroying one forgets nothing.
  - **A tree that root destroys is left in the registry of whoever asked,** as a tree that is
    gone: it is listed as missing, and the symlink that pointed at it points at nothing.
    Another tree is made current, or it is forgotten, by the user.
- **Registering a tree** does not make it current. **Making a tree current** needs it to be at
  its path: a tree that is gone is `invalid-tree`. **Forgetting a tree** takes it out of the
  registry and leaves its files.
  - **The current tree is not forgotten while it is the only one the registry has:** that is
    `invalid-request`. So there is a current tree for as long as there was one.
  - **Where the current tree is forgotten, the first of the rest is made current:** the first,
    in the order of their names, that is at its path. Where none of the rest is at its path,
    the symlink is taken away and no tree is current.
  - A tree that is not the current one is forgotten whether it is the only one or not.
- **A tree that is gone stays in the registry,** is listed as missing, and is not acted on. If it
  comes back to its path, it is used again.
- **Trees are listed** in the order of their names, as text, each with whether it is current and
  whether it is missing.

### A tree's configuration

A tree's configuration says what the tree is, and nothing about what is in it. It is kept in
the tree's database, in the namespace `tree` of `config`: there is no file of it.

- **What it says:**

  | Setting | Is | A new tree has |
  |---|---|---|
  | `os` | `darwin` or `linux` | what the tree is made for |
  | `arch` | `arm64` or `x8664` | what the tree is made for |
  | `security` | `default` or `offline` | `default` |
  | `history` | how many of the last transactions keep what they removed in the cache, so that they are reversed without fetching: 0 to 65535 | 5 |

- **The platform is the tree's own.** It is said when the tree is made and is not taken from
  the machine the tree is on after that, so a tree for `linux-arm64` can be on a Mac. It is a
  machine's platform: `all` is not one, and neither is `darwin` with `x8664`, which is
  `invalid-platform`.
- **It is read without Pkl,** and says the same to whoever reads it, as whichever user.
- **It is held to what a tree may be when it is read:**
  - a `security` that is neither, a `history` that is not digits from 0 to 65535, and a
    name that is none of the four are `invalid-tree`;
  - `os` and `arch` are said together: one without the other is `invalid-tree`.
- **What it does not say is as a new tree has it,** and the platform is then the machine's. A
  tree that is opened to be changed and does not say all four is made to say them. One that
  is only read is not written.
- **`security` and `history` are changed** on a tree that was opened to be changed, by
  setting them, and unset they are what a new tree has. **The platform is not changed:**
  setting `os` or `arch` to what the tree is not, and unsetting either, is `invalid-platform`.
- What it is written as: `os`, `arch` and `security` as a `String`, and `history` as an
  `Int`.

### A tree's own directory, and opening a tree

- **A tree's own directory is `.ops`,** in its root. In it are:

  | Name | Is |
  |---|---|
  | `state.db` | the tree's database |
  | `Treefile` | the Treefile that was last applied to the tree, if it keeps one |
  | `.lock` | the file a change to the tree locks |
  | `cache` | the copies of repositories' metadata, and archives that were fetched |

- **Everybody may read what is in it, and only the tree's owner writes it.** Directories are made
  with mode `0755` and files with `0644`, whatever the mask of the process that makes them. It
  holds no secret: the keys are the user's and are not in a tree.
- **A tree is made** by making its root if it is not there, then `.ops` with `cache` and `.lock`
  in it, and last `state.db`, whole and with the configuration in it: that is what makes a
  directory a tree. A root that has a `.ops` already is `tree-exists`. A root that has other
  things in it is made a tree as it is.
- **A directory is a tree by its database:** a file at `.ops/state.db` whose first bytes say it
  is a SQLite database with the application id of a tree's. Nothing else is read to tell. A
  tree of Orbital 0.2 has a `state.db` that is no SQLite file, and is no tree of this one.
- **A tree is opened to read it or to change it,** and every operation is one or the other.
  - **To read,** nothing is locked, and whoever can read can. Any number read at once, and
    while a change is made.
  - **To change,** whoever does it must be the tree's owner, and holds the tree's lock until it
    is done, so that a tree has one change at a time. A second waits for the first.
- **A tree is its owner's:** the user who owns its root.

  | The tree is | And is to be changed by | Which is |
  |---|---|---|
  | a user's | that user | allowed |
  | root's | root | allowed |
  | root's | a user | `privileged` |
  | a user's | another user | `not-owner` |
  | a user's | root | `not-owner` |

  `privileged` is the one that running again as root answers, and is said before anything is
  waited for. A user's tree is not changed by root as root: what root wrote in it, its owner
  could not change afterwards.
- **A program that is run as root on a user's tree becomes the tree's owner,** before it opens
  the tree and for good: the user and the group that own the tree's root. From there on it
  changes the tree as its owner does, and what it writes is the owner's, as if the owner had run
  it. It gives up root's other groups too, and cannot be root again. A program does this by
  asking for it: it is not done for a program that only opens a tree, since it changes who the
  whole process is.
- **The lock** is on `.ops/.lock`, which stays when the lock is given up: a file that was
  deleted could be locked by one change while the next made and locked another of its name. The
  configuration is read once the lock is held.

### What is installed

A tree's database, `.ops/state.db`, is a SQLite database with application id 1330795348 and
version 4, made with the statements of `sql/state.sql`. It is made the first time the tree is
opened to be changed, for everybody to read, and what reads it opens it read-only. It keeps a
journal beside it while it is being changed, and no log that a reader would write to.

- **A database of version 1, 2 or 3 is a tree's too.** The first has every table but
  `config`, which version 2 added. Neither of those has the two tables of a tree's intent,
  which version 3 added. None of the three has `rendered`, which version 4 added.
  - Opened to be read, it is read as it is, and has nothing in the tables it lacks: whoever
    reads a tree need not be who may change it.
  - Opened to be changed, it is made version 4 first, with the statements of
    `sql/state-1-to-2.sql`, `sql/state-2-to-3.sql` and `sql/state-3-to-4.sql`, each where
    it is of the version before, and is then the same as one that was made so.
  - Any other version is `unsupported-version`. So an Orbital from before a version does
    not open a tree that a newer one has changed.
- **What was written when the tree was configured is in `rendered`:** each file a template
  wrote, by where it is in the tree, with the package whose template it is, the template's
  name, and the digest of what was written. It goes with its package's row. A package that
  has a template and no row here for it has not been configured. See "Configuring a tree".
- **A tree's intent is in `intent` and `intent_layer`.** `intent` has what is said, each a
  kind, a name and a value: `setting` for `os`, `arch`, `security` and `history` where they
  are said, `repository` with the repository as JSON, `package` with what is asked of it,
  and `property` with what a property came to and what it is written as. Each kind is in
  its own order. `intent_layer` has the Treefiles it is from, in the order they were
  applied: how each was applied, what it was named, when, its text, and whether it can be
  evaluated again. A tree with no row there has no intent.
  - `intent` has also `config`, for what the tree is told: a row for each namespace, of the
    type `namespace`, and one for each setting, named `namespace.name`; and `template`, for
    a template of the tree's own, named `publisher/name:template`, whose value is the
    template as JSON without its package and name.
  - `intent_layer_file`, which version 4 added, has the files a Treefile named and did not
    import, each by the Treefile it is of, where it was beside it, and its text.
- **What a tree was told that is no package and no repository is in `config`,** each a name, a
  type and a value as text, under a namespace that says what it is for. The namespace
  `properties` is the values the properties of the tree's Treefiles were given, under Treefiles.
  - One is set and unset by its namespace and name, with the rest as they were. A namespace
    is also set whole, as applying a Treefile sets `properties`: what it had and is not said
    again is gone.
  - What a tree was told is read in the order of the namespaces, and then of the names.
  - **A value is a `String`, an `Int`, a `Float` or a `Boolean`,** or it is `other`: what is
    none of them, a listing say, as JSON.
- **`sys` is what the machine is,** and is not in the table: it is found each time it is
  read, and is not set. A machine is not what it was when a tree was made on it, and a tree
  is not always on the machine it was made on.

  | Name | Is |
  | --- | --- |
  | `cores` | the machine's logical processors |
  | `memory` | the machine's memory, in bytes |
  | `cores_limit` | the processors a container is held to, which may be a part of one |
  | `memory_limit` | the memory a container is held to, in bytes |
  | `cores_usable` | the lesser of `cores` and `cores_limit`, whole, and at least 1 |
  | `memory_usable` | the lesser of `memory` and `memory_limit` |
  | `hostname` | the machine's name |
  | `fqdn` | the machine's name with its domain, where the machine says one |
  | `domain` | that domain: what follows the first `.` of `fqdn` |
  | `os`, `os_version`, `arch` | the system that is running, which need not be what the tree is for: `os_version` is the kernel's release on Linux, and the version of macOS on a Mac |

  - **A machine's name with its domain is what the machine itself says,** in its name, its
    `/etc/hosts` and its `/etc/resolv.conf`. Nothing is looked up: so it is the same with no
    network, and takes no time, and is not always what a lookup of the name would give.
    1. A name with a `.` in it has its domain already, and is it.
    2. Otherwise, where a line of `/etc/hosts` has the name among its names, the first name
       on that line that is the name and then a `.` and more.
    3. Otherwise, where `/etc/resolv.conf` says a domain, the name, a `.` and it: the
       domain is what follows `domain`, or the first of what follows `search`, on whichever
       such line is last.
    4. Otherwise the name alone, and there is no `domain`.

    Names are compared without regard to case, what follows a `#` on a line is not read, and
    a `.` at the end of a domain is left off.
  - **The two limits are there only where there is one,** and so is `domain`. A number that may be a part of a
    processor is written in full and with its fraction: `1.5`, `4.0`.
  - **What a container is held to is read from Linux's cgroups,** of either version, as the
    files they are. The cgroup the process is in is what `/proc/self/cgroup` says, and it is
    held to the least of what that cgroup and each one above it is held to.
    - Version 2 is where `/sys/fs/cgroup/cgroup.controllers` is. The cgroup is the line
      `0::<path>`, memory is `memory.max`, and processors are `cpu.max`, a quota and a
      period. `max` is no limit.
    - Version 1 is otherwise. Memory is `memory.limit_in_bytes` under
      `/sys/fs/cgroup/memory`, in the cgroup the line with `memory` names. Processors are
      `cpu.cfs_quota_us` over `cpu.cfs_period_us`, under `/sys/fs/cgroup/cpu` or
      `/sys/fs/cgroup/cpu,cpuacct`, in the cgroup the line with `cpu` names.
    - A memory limit of 2^62 or more, a quota that is not over 0, and what is no number,
      are no limit. A cgroup that is named and is not there is passed over, and the root
      is read still: a container may see the host's names.
  - What a container is promised and is not held to cannot be read from inside one.

- **A package is installed once,** whatever its version: the row of a package is found by its
  publisher and name. The row has the package's whole manifest as it is written, and its header
  apart, so that what the solver takes is read without the manifests. It also has whether the
  package was asked for, as opposed to brought in by something that needs it, whether it is
  frozen, and the id of the transaction that installed it.
- **Recording a package** that is recorded already replaces the row and its paths, in one
  write. Asked for or not, and the transaction, are as the new record says. Frozen stays as it
  was.
- **Freezing** is of a package that is installed, and so is saying whether it was asked for:
  either on a package that is not is `not-installed`.
- **Each path of each package has a row,** with what the package has there: `dir`, `file` or
  `symlink`. Only the paths a manifest lists are rows. The path of a `Template` is not one:
  nothing is written there until a tree is configured, which is not built.
- **Two packages cannot both have a path, unless both have a directory there.** A package also
  has, as directories, the paths above everything it lists, whether or not it lists them. So a
  file or a symlink of one package, where another has something beneath, is a clash too.
- **Before anything is installed, the clashes are found** for the packages that are coming and
  those that are leaving together: between two that are coming, and between one that is coming
  and one that is installed and stays. A package that is coming takes the place of the installed
  one of its name, which is not in its way. A clash is written
  `<path>: <package> has a <kind>, and <package> has a <kind>`, the two in the order of their
  names, with `has what is beneath it` for a path a package has only as the directory of
  something it lists. Clashes are in the order of their paths.

### Transactions

A transaction is the record of one change to a tree's packages: what was asked for, and each
thing that is done to fulfil it. It is there so that a change can be pointed at by its id and
reversed, and so that one that did not finish can be taken up again. It does not make the
writing of files into one step. The transactions are in the tree's database.

- **A transaction has** its id, which says when it began; the jobs as they were asked, in order;
  the policy, `updated` or `installed`; the id of the transaction it reverses, if it reverses
  one; how it stands; and its operations, in order.
- **An operation** installs or removes one package, named by its id, and is done or not.
  - One that installs says whether the package is recorded as asked for, and whether it is
    frozen once it is installed.
  - One that removes says whether the package was asked for and whether it was frozen. That is
    read from what is installed when the transaction begins, so that the package can be put
    back as it was.
- **It stands** `open`, `done` or `abandoned`.
- **Beginning** records the whole of it at once, every operation not done. It is refused with
  `not-installed` if an operation removes a package that is not installed in that version, with
  `no-such-transaction` if the one it reverses is not there, and with `invalid-transaction` if
  the id is used already.
- **What is installed in place of another version says that it takes that one out.** A
  transaction that installs a package of a name that is installed, and has no operation that
  removes the one that is, is `invalid-transaction`. So the record has what there was before.
- **A tree has one open transaction at most.** While one is open, beginning another is
  `unfinished-transaction`, and so is freezing, thawing, and saying whether a package was asked
  for.
- **Operations are done in order.** The first that is not done is the only one that can be said
  to be done, and saying so changes what is installed in the same write:
  - for one that installs, the package's manifest is recorded, which has to be the manifest of
    the operation's package, with the transaction as the one that installed it;
  - for one that removes, the package is taken out, if it is still there in that version. Where
    an operation before it installed another version of the name, that one took its place
    already and stays.

  Anything else is `invalid-transaction`.
- **Finishing** closes an open transaction whose operations are all done, as `done`.
  **Abandoning** closes an open one as it stands, as `abandoned`, and changes nothing that is
  installed. Either on a transaction that is not open is `invalid-transaction`, and so is
  finishing one with an operation that is not done.
- Transactions are listed oldest first, which is the order of their ids.

### Doing a transaction on a tree

A transaction is begun, and then done. Both are of a tree that was opened to be changed:
on one that was opened to read they are `read-only`. The packages a transaction installs are
handed in, each a manifest and the contents of its files, and are taken as they are: whether a
package is its publisher's is looked at where it is fetched.

- **Beginning looks for what would stop the transaction, and writes nothing to the tree but its
  record.** It is refused, and nothing is recorded:
  - while another transaction is open: `unfinished-transaction`;
  - where a package to install is not handed in, with the error of whoever hands them in, and
    where what is handed in for it is another package: `invalid-transaction`;
  - where two packages would have one path, among those that are coming and those that are
    installed and stay: `clash`, with each clash;
  - where what is in the tree is in the way of a package, or a package names a user or a group
    the machine does not have: `in-the-way` and `no-such-owner`;
  - where a package has a path in the tree's own directory, `.ops`: `in-the-way`.
- **Doing it does each operation that is not done, in order, and then closes it.** That is how
  a transaction is done the first time, and how one that did not finish is taken up again. One
  that is not open is `invalid-transaction`, said before anything is written.
  - **Installing** puts the package's files in the tree, and then records the package. Where
    another version of the package is installed, what only that one had is taken out once the
    new one's files are in, and before the package is recorded.
  - **Removing** takes the package's files out, apart from every path that a package which
    stays has something at or beneath, and then takes the package out of what is installed.
    Where the package is not installed in that version any more, there is nothing to take out.
  - An operation's files are written before it is recorded as done. One that is done again,
    because the record was not written, writes the same files.
- **An operation that fails stops the transaction where it is.** What was done before it is
  done and recorded, what the failed operation wrote stays in the tree, and the transaction
  stays open.
- **Abandoning** closes an open transaction as it stands. The tree is left as it is: what a
  failed operation wrote is then no package's.
- **Owners are applied by who owns the tree:** in a tree that root owns, the machine's users
  and groups, and in any other, none.

A tree's database is made with the tree, so that what only reads a new tree finds one.

### Refreshing a tree

A refresh brings the publishers' trust snapshots and the copies of the repositories' metadata
up to date. It is of a tree that was opened to be changed, is not a transaction, and can be
done while one is open. What is outside the tree is handed in: how a publisher's trust is
looked up, and how the store of a repository is reached.

- **Each repository of the trust list that is used is refreshed,** in the order they come. One
  that is not used is left alone. Where the tree was opened with repositories of its own, as
  under Orbital on a tree, it is those that are refreshed, and none of the trust list.
- **The trust** is the publisher's snapshot.
  - Where the tree's security is `default`, a snapshot that has run out, or that the tree does
    not have, is looked up again and kept in place of the one there was. A lookup that fails
    is `trust-lookup`, which names `offline`, and so is one that finds another publisher's.
  - Where it is `offline`, nothing is looked up. The snapshot the tree has is used, however
    old it is, and a publisher the tree has none of is `no-trust`.
  - A publisher is looked up once in a refresh, for all of its repositories, unless the lookup
    failed, when it is tried again for the next.
- **A publisher's trust is found in two parts,** as it is published. Its roots are found by its
  name. The certificate of a key that signs, and of the key that issued it, are found by the
  key, which a signature names: nothing lists a publisher's keys.
  - **Looking a publisher up** gives its roots, and everything the snapshot the tree has of it
    holds, looked up again. What is no longer published is gone from what is kept, which is how
    a key that was withdrawn stops verifying.
  - **Before what a repository lists is verified,** the keys that signed it are known from its
    metadata. The certificates of those the snapshot does not have, from the key up to its
    root, are looked up and kept with the snapshot, and what was fetched is then verified once.
    So a key is looked up the first time something it signed is seen, and not again.
  - A key the publisher has no certificate for is not an error: what it signed does not
    verify, and is left out as below. A lookup that fails is `trust-lookup`.
  - Where the security is `offline` no key is looked up, and what the snapshot does not cover
    does not verify.
- **Where a repository is,** of one that was added by its shorthand, is found again before it
  is read: see A repository that was added by its shorthand. One whose records cannot be looked
  up, or no longer say where it is, is not refreshed, and the others are.
- **The metadata** is refreshed for each platform the tree takes packages of, its own first,
  into the tree's cache, as a repository is read.
- **A refresh says whether it was whole.** What it gives is what each repository gave, in the
  order they come, and with that: the repositories that could not be refreshed, each with why;
  the packages that repositories list and that did not verify; and whether every repository
  was refreshed. What refreshing a repository gave and what refreshing one platform of it gave
  are two things with two names.
- **A repository that cannot be refreshed does not stop the others.** What is said for each,
  in the order of the trust list, is how the metadata of each platform stands, changed,
  unchanged or absent, with the packages that did not verify, or the error that stopped it.
- **What only reads looks nothing up.** It can ask for the snapshot the tree has of a
  publisher, and is told whether that has run out, so that it can say that a package may not
  verify as it would after a refresh.

### Reversing a transaction

Reversing a transaction puts back the packages it changed, as they were before it. It is a
transaction of its own, which says which one it reverses.

- **What a transaction did to a name** is the build that was installed before it, or none, and
  the build it left, or none. Only its operations that are done count, so one that was
  abandoned is reversed as far as it went. A name it left as it found it is not reversed.
- **A transaction is reversed only while every package it changed is as it left it:** what it
  installed is installed in that build, and what it took out is not installed in any. Where a
  package was changed since, it is `not-reversible`, which names the last transaction that
  changed it: that one is reversed first. So the last transaction can always be tried, then
  the one before it, and one that has nothing to do with those after it at any time.
- **Nothing is reversed in part.** One that is open is `invalid-transaction`, and one that
  changed nothing is `not-reversible`.
- **The reversal** asks, for each name, for the build there was before, exactly, or that the
  name not be installed. Its operations install what is put back, in the order of the names,
  and then remove what the transaction left. A package that is put back is as it was, asked
  for and frozen.
- **It changes no package the transaction did not.** The solver is asked, with nothing to
  choose from but what is put back, and it says whether the packages that stay allow it:
  - `frozen` where a package that would be taken out is frozen;
  - `unsolvable`, with why, where a package that stays would not have what it needs, or
    cannot be beside what is put back;
  - `not-reversible` where the only way would change another package.
- **Then it begins as any transaction does,** with the same checks, and is done the same way.
  The packages it installs are handed in. Any transaction can be reversed, a reversal too,
  however long ago it was: how many transactions' archives the cache keeps is how many can be
  reversed without fetching.

### The trust list

The trust list is the repositories a tree takes packages from. It is in the tree's database,
and so are the trust snapshots of the publishers.

- **An entry has** the repository's address, which says its publisher and its name; whether it
  was added by its shorthand, in which case where it is is looked up again each time the tree
  reaches it, and the address is only where it was last found; where to publish to,
  if that is somewhere else; its channels; its priority; how many versions of a package a
  publish keeps, where 0 keeps them all; whether the tree uses it; and the name of a credential
  to fetch with and of one to publish with. An entry names a credential and does not hold one.
- **An entry names at least one channel:** one with none is `invalid-channel`. Where it
  publishes to is the same repository, by publisher and name, and a credential's name is not
  empty: otherwise `invalid-repository`.
- **A repository is in the list once,** by its publisher and name, wherever it is. Adding it
  again is `repository-exists`: another channel of it is a change to its entry. Changing or
  removing one that is not in the list is `no-such-repository`.
- **The repositories come in the order of their priority,** a lower number first, and then of
  their publisher and name.
- **The list is not changed while a transaction is open:** that is `unfinished-transaction`.
- **The whole list is put in the place of the one there is at once, or not at all.** Every entry
  is looked at first, and a repository that is among them twice is `invalid-repository`. Then
  what is missing is added, what differs is changed and what is not among them is taken out, in
  one transaction of the database. Where it is refused the list is as it was, and so are the
  trust snapshots.
- **A trust snapshot is kept for each publisher,** as opki writes it, and a later one takes its
  place. It is kept while a transaction is open too. It goes when the publisher's last
  repository is taken out of the list.
  - The snapshot of a publisher whose repository was given for what is opened, and is not in
    the list, is kept the same way and in the same place. It is of no repository of the list,
    so it goes when the list is next put in the place of the one there is, or the last
    repository the list has of that publisher is taken out: it is looked up again when it is
    next needed, and with `offline` that publisher is then `no-trust`.

### A repository that was added by its shorthand

A repository is added to a tree by its address or by its shorthand. Where the shorthand was
used, the shorthand is what the tree keeps, and where the repository is is found again each
time: a publisher moves a repository by changing its record, and every tree follows with
nothing done on the machine.

- **Adding one** looks up the publisher's records and finds the record of the repository's
  name, as a shorthand is resolved. What is kept is the entry, which says it was added by its
  shorthand, with the address that was found as where it was last found. No record of the name
  is `no-such-repository`, a record that is no address or is another repository's is
  `invalid-repository`, and records that cannot be looked up are `trust-lookup`: nothing is
  added. Where the security is `offline` nothing is looked up, so one is not added by its
  shorthand: that is `invalid-request`, and it is added by its address.
- **A Treefile that gives one by its shorthand** adds it as adding one does, by the same
  lookup, and the entry is the same: added by its shorthand, with where it was found.
  - Where it is is found before anything of the tree is changed, and before a tree is made.
    One that is not found fails the apply with what adding it would: `no-such-repository`,
    `invalid-repository` or `trust-lookup`. No tree is made, and a tree that is there is as
    it was: its trust list, what it is and its intent.
  - **One the tree has by its shorthand already is not looked up to apply the Treefile.** Its
    entry is as the Treefile says with where it was last found, and where it is now is found
    when the tree next reaches it, as always: applying refreshes the tree, which does.
  - Where the security is `offline`, as the tree is opened or as the Treefile says, one the
    tree does not have by its shorthand is `invalid-request`, as adding it is. One it has is
    where it was last found.
  - What is given when a tree is configured is held to the intent, which has the shorthand:
    where the repository is is nothing to it, and nothing is looked up.
  - To see what applying would do looks the records up to say where each such repository is,
    changes nothing, and says so where it cannot.
- **One that was added by its address** is where its entry says, always. Nothing is looked up
  for it, whatever records its publisher has.
- **Where it is is found whenever its store is opened:** to refresh it, to fetch an archive
  from it, to list everything it has, to fetch a package without installing it, and to change
  it. What reads only the tree's copies of its metadata, or has the archive in the cache
  already, opens no store and looks nothing up.
- **A publisher's records are looked up once while a tree is open,** for all of its
  repositories, and each time a tree is opened and reaches one. They are not kept between:
  what the tree keeps is the last address, and no time that the records are good until.
  - This is where it is not as a publisher's trust is. A trust snapshot is kept with when it
    runs out, and is not looked up again until then. Where a repository is is looked up each
    time, since a tree is to follow a move when it is made, and the tree's database has
    nowhere that says how long records were good for.
- **How it is looked up is as a publisher's trust is,** by the tree's security:
  - `default`: it is looked up. Records that cannot be looked up are `trust-lookup`, which
    names `offline`, and nothing is read from where the repository was last found.
  - `offline`: nothing is looked up. The repository is where it was last found, which is what
    its entry has.
- **One that has moved** is one that is found somewhere other than its entry says.
  - It is said, once, to what listens and as a warning in what is logged: which repository,
    where it is now, and where it was.
  - A tree that was opened to be changed keeps the new address in the entry. Nothing else of
    the entry changes, and it is kept while a transaction is open too, as a refresh is done.
  - It forgets which version of the repository's metadata its copies are, for every platform
    it takes: a version is a store's to say, and means nothing at another place. So the
    metadata is read whole from where the repository is now, whatever version it says it is.
  - A tree that was opened to read follows the move for as long as it is open and keeps
    nothing. The next that is opened to be changed keeps it, and says it again.
- **A move cannot make a tree take what its publisher did not sign.** Nothing about verifying
  changes with where a repository is: metadata is read as untrusted wherever it comes from,
  every header is verified against the publisher's keys before anything acts on it, and an
  archive that is fetched must be the package the metadata lists. Where a repository is says
  only where to read from. So whoever can change a publisher's records, and has none of its
  signing keys, can point a tree at a place that has nothing, or old packages the publisher
  did sign, and no more than that.
- **A record that is gone,** or that has come to say another publisher's repository or
  another name, is `no-such-repository` or `invalid-repository` for that repository, each time
  it is reached. At a refresh it is not refreshed, as any repository that cannot be reached is
  not, and the others are.
  - Its entry stays, with where it was last found, and so do the tree's copies of its
    metadata and the archives in the cache: it is taken out of the tree as any repository is,
    and with `offline` it is used as it was last found.
- **Publishing** is to where the entry says it is published, where it says, and nothing is
  looked up for that. Otherwise it is to where the repository is, which is where it is found
  now.
- **What is listed of the trust list** says of each repository whether it was added by its
  shorthand, and its address, which of such a one is where it was last found.
- **One that is given for what is opened,** and is not of the trust list, is all of this but
  where what is kept is kept: see Orbital on a tree. Where it was last found is in the tree's
  cache, and nothing of it is written to the trust list.

### The cache

A tree's cache is `cache` in its own directory. It holds what was fetched, and all of it can be
fetched again.

- **In it are:**

  | Path | Is |
  |---|---|
  | `metadata/<publisher>/<reponame>/<os>-<arch>.db` | the copy of a repository's metadata for a platform, and with `.tag` after it, which version that is |
  | `metadata/<publisher>/<reponame>/address` | where a repository that was given for what is opened was last reached: its URI, on a line |
  | `packages/<publisher>/<name>@<version>-<os>-<arch>.opkg` | the archive of a package |

- **Nothing is deleted from it without being asked.** Cleaning and clearing are of a tree that
  was opened to be changed: on one that was opened to read they are `read-only`. Both can be
  done while a transaction is open.
- **Cleaning keeps what the tree can still use:**
  - the copies of metadata of the repositories in the trust list, used or not, for the
    platforms the tree takes packages of: its own, its operating system's `all`, and `all-all`;
  - where the tree was opened with repositories of its own, the copies of metadata of those
    too, and where each was last reached. A tree that is opened without them keeps neither:
    they are cache, and a repository that is given again is read again;
  - the archives of the packages that are installed, each for the platform it is installed
    for;
  - the archives of the packages that the last transactions removed, so that those can be
    reversed: as many transactions as the tree's `history` says, counting every
    transaction however it stands. An operation does not say which platform its package was
    for, so an archive of it for any platform the tree takes is kept;
  - the archives of every package of a transaction that is open, installed or removed.
- **Everything else in the cache is deleted,** whatever it is, and then every directory that
  is left empty. A symlink is deleted and not followed.
- **Clearing deletes everything in the cache.**
- **Both say what was deleted:** each file, as its path in the cache, in order, and how many
  bytes they were together.

### Putting a package's files in a tree

- **A template is passed over.** What a `Template` writes is written when a tree is configured,
  which is not built. Until it is, a tree is as though the package had none: nothing is looked
  for, written, recorded, verified, repaired or taken out at its path, and no directory is made
  for it. The file it is made from is a file as any other.
- **Before anything is written, what would stop it is found,** and then nothing is written:
  - where a file or a symlink is to go and there is a directory with something in it:
    `in-the-way`;
  - where a directory that the package has something in, and does not list, is something other
    than a directory: `in-the-way`. A symlink that leads to a directory is one;
  - where owners are applied, a user or a group that the machine does not have:
    `no-such-owner`.
- **What a package has takes the place of what is there:** a file or a symlink gives way to
  anything, and an empty directory gives way to a file or a symlink. A directory that is there
  where the package has a directory stays, with what is in it, and is given the package's mode.
- **A file is written beside where it goes and put in place whole,** by a rename, and a symlink
  is too. A program that is running is never half written over.
- **A directory that a package has something in and does not list** is made with mode 0755 if
  it is not there.
- **A directory's mode is set after its contents are written,** so that one without write
  permission still receives them.
- **Owners are applied in a tree that root owns,** and nowhere else.
  - There, each directory, file and symlink is given the user and group the package names, on
    the thing itself and never on what a symlink leads to, and its mode whole, set-user-id,
    set-group-id and sticky bits too. The owner is set before the mode.
  - **On a Mac the group `root` is `admin`,** whatever platform the package is for: a Mac has no
    group `root`.
  - In a user's tree everything is the tree's owner's, the users and groups a package names are
    not looked at, and a mode is applied without those three bits.
  - A mode is applied as it is written in both, whatever the mask of the process.
- **A failure stops it.** What was written so far stays, and the transaction stays open.

### Taking a package's files out

- **A file or a symlink is deleted,** whatever it now holds.
- **A directory goes only if it is empty,** and so does a directory the package has something
  in and does not list.
- **What another installed package has stays,** and so does every directory that one has
  something in. When a newer version takes the place of an older, the newer one's files are put
  in first, and then what only the older one had is taken out.
- What is not there any more is no error, and a directory where the package had a file or a
  symlink is left as it is.

### Signing keys

- **A signing key is the user's, and not a tree's.** It is kept in the user's directory for
  orbital, in `signing.db`: a SQLite database made with the statements in `sql/signing.sql`, with
  the application id 1330795339 and the user version 1. So signing needs no tree.
- **A row is a publisher's key:** the `publisher`; the `certificate`, as PEM; and the `key`, as
  PKCS #8 in PEM. opki signs with the key alone. The certificate is kept to look at: it says
  whose the key is, what it is called, and from when until when.
- **A key is kept with its certificate, for the publisher the certificate names.** The
  certificate must be a signer's, and the key must be the certificate's: otherwise `invalid-key`.
- **A publisher has one key.** Keeping another for a publisher that has one is `key-exists`,
  unless the one it has is to be replaced, which has to be asked for.
- **Keys are not encrypted.** What protects them is that the store and its directory are the
  user's alone: the directory has mode `0700` and the file `0600`, and both are made so. A
  store that is another user's, or that has any permission for group or others, on it or on its
  directory, is `invalid-key`, and no key is read from it. A file that is not a key store is
  `invalid-key` too.
- **What is listed** is each key's publisher, key id, algorithm, the certificate's name and the
  times it is valid between, in the order of the publishers. A key is never written out with
  it.
- **Taking a publisher's key out** where it has none is `no-such-key`.

### Looking at a tree against what is installed, and putting it right

What is installed is what the tree's database says: each package's manifest, with every
directory, file and symlink it has. The tree is looked at against that, and where it differs
it is put right. Nothing of what is installed changes by it, so no transaction records it.

- **Verifying** looks at every installed package, or at those that are named, and gives each
  way the tree is not as the package has it. Nothing is changed, and a tree that was opened to
  read is enough. An issue is a package, a path, what the package has there, and a fault:

  | Fault | What it is |
  |---|---|
  | `missing` | Nothing is there, or what is above it is no directory. |
  | `wrong-kind` | Something else is there: a directory where a file is to be, and so on. A symlink is not the file or the directory it leads to. |
  | `size` | A file is not as long as the package's. Its contents are not read. |
  | `contents` | A file is as long, and the digest of its contents is not the package's. |
  | `mode` | The permissions differ. |
  | `owner` | The user or the group differs, or the machine has no such user or group. |
  | `target` | A symlink leads somewhere else. |
  | `unreadable` | It could not be read, so what it is is not known. |

  - Issues are in the order of the packages' names, and those of a package in the order of
    their paths. One path may have several: a file whose contents and permissions both
    differ has both said.
  - **Owners are looked at in a tree that root owns,** where they are applied, and
    permissions whole. In any other tree owners are not looked at, and set-user-id,
    set-group-id and sticky are not, since they are not applied there.
  - **A directory that several packages list** is as any one of them has it: the last that
    was installed set it. It is an issue only where it is as none of them has it.
  - **A directory a package has something in and does not list** is to be there, as a
    directory or a symlink that leads to one. Its permissions are nobody's to say.
  - A symlink's permissions are not looked at.
- **Repairing** verifies, and puts right what is found.
  - What is only permissions or an owner is put right where it is. A directory that is gone
    is made, and a symlink is made again. None of that takes the package's archive.
  - **A file that is gone, is something else, or has other contents is written again from
    the package's archive,** beside where it goes and put in place whole, as an install
    writes it. Only the files that differ are written. The archive is the one in the cache,
    or is fetched from a repository and verified as one that is installed is.
  - **Where the archive cannot be got,** the file is left and said, with why, and the rest
    is put right all the same. That is so of a package no repository lists any more, and of
    one that was taken into the tree from a tree of Orbital 0.2, which has no archive.
  - **A file is written only where the archive has it with the digest that was installed.**
    A package that was taken from a tree of Orbital 0.2 has the digests of what was in the
    tree, which an archive of its name may not have.
  - **What is in the way gives way as for an install:** a file or a symlink is replaced, and
    so is a directory with nothing in it. A directory with something in it is somebody's,
    and is left and said.
  - One thing that cannot be put right does not stop the rest.
  - It is not done while a transaction is unfinished, `unfinished-transaction`: what the
    transaction has yet to do would be taken for what is wrong. A tree opened to read is
    `read-only`.

### Configuring a tree

Applying builds the base: packages are fetched, verified and unpacked. Configuring makes
what was built ready to run. The two are the **phases** of what is done to a tree, and an
action is of one: a `Dir`, a `File` and a `SymLink` are of applying, and a `Template` is of
configuring.

- **Configuring is asked for.** Nothing is configured for a package being installed.
- **It needs the tree and the machine, and nothing else.** No repository is read and
  nothing is fetched: a template is a file the package installed. So a tree is built on one
  machine and configured on another.
- **A template** is text with Pkl in it, in a file named `.otpl`, which nothing holds it
  to.

  | Written | Is |
  | --- | --- |
  | `<%= expression %>` | a Pkl expression, whose value is written |
  | `<% code %>` | a piece of a Pkl object body: `for (x in xs) {`, `when (c) {`, `} else {`, `}`, `local x = …` |
  | `<%# words %>` | a comment, which writes nothing |
  | `<%%` and `%%>` | a `<%` and a `%>` that are text |

  - Everything else is text, and is written as it is.
  - **A line that holds only tags that write nothing leaves no line:** the blanks before
    them and between them are not written, nor is the end of the line. A tag that writes
    nothing is one of code or a comment, and a blank is a space or a tab. The first line
    and the last are lines as any is.
  - **`<%-` takes the blanks before it, and `-%>` the blanks after it and the end of the
    line.**
  - The end of a line is a line feed, or a carriage return and a line feed.
  - A tag ends at the first `%>` that has no `%` before it, and a `%%>` in one is a `%>`
    there. A tag that is not closed is `invalid-template`, with its line.
- **A template is made a Pkl module,** text for text, and the module is evaluated. Its text
  is the elements of a listing: text is a string, an expression is a string that is
  interpolated, on one line, and code is put in as it is. Each line of the module is known
  for the line of the template it is from.
- **A template reads four things,** each by its name, and nothing else: not the environment,
  no file, and nothing over the network. What would is refused, and nothing is asked of the
  network to refuse it.

  | Name | Is |
  | --- | --- |
  | `cfg` | what the tree was told, by namespace: `cfg.app.port`. Every namespace but `tree`, `properties` and `sys` |
  | `pkg` | the package the template is of: its `name`, its `publisher`, and its `version`, which is the release, `1.4.0`, without when it was built |
  | `tree` | the tree: its `root`, `os` and `arch`, and as `tree.properties` what the properties of its Treefiles came to |
  | `sys` | what the machine is, found when the tree is configured |

  - Each is an object that has what it has: a name that is not there is an error when it is
    read. A name that is no name of Pkl's is read between backticks, `` cfg.app.`log-level` ``.
  - A setting that is a mapping is an object too, read by its names, and one that is a list
    is a listing.
  - `sys.memory`, `sys.memory_limit` and `sys.memory_usable` are sizes, `16.gib` say.
    `sys.cores_limit`, `sys.memory_limit` and `sys.domain` are null where the machine has
    none.
- **Everything is evaluated before anything is written.** Where one template cannot be,
  nothing is written, and the tree is as it was. That is `pkl`, and it says which template
  of which package, and the line of it where the evaluator knows.
- **What is written is the package's.**
  - It is put in place whole, with the mode its template says: and in a tree that root owns
    the user and group too. In any other it is whoever configures, and its mode is without
    its set-user-id, set-group-id and sticky bits, as a package's file is.
  - It is recorded with the digest of what was written.
  - **One that was changed by hand is written over.** What is to be different is said in
    what the tree is told.
  - A path another package has, or another package's template wrote, or that is in the
    tree's own directory, is not written: that is `invalid-tree`, before anything is. So is
    one with a directory at it, or with something above it that is no directory. This is
    looked for of every package before anything of any is written.
  - What a package's templates wrote and write no more is removed.
- **The path a template writes is its package's from when the package is installed,**
  written or not: it is recorded with the paths the package has, as of kind `template`. So
  another package that has anything there, or beneath it, is a `clash`, and whose the path
  is is known.
- **What a template wrote goes when its package does.** Where a package is replaced by
  another version:
  - what it wrote stays where the new one has a template that writes there, and is
    recorded of the new one as it was written, until it is written again: so it is the
    package's throughout, and goes with it;
  - what it wrote goes where the new one has nothing there;
  - and where the new one has a file there, the file is the new one's, and is not touched.
- **Looking at a tree looks at what was written:** a file that is gone is `missing`, one
  that is no file is `wrong-kind`, and one that is not what was written is `contents`, each
  of kind `template`. They are held to what was recorded, since they are in no archive.
- **Putting a tree right writes them again,** by configuring the package, after its own
  files are put right: a template is one of them. Where it cannot be configured, that is why
  they are not put right.
- **Packages are configured in the order of their names.** Nothing a template does depends
  on another's.

### Transaction ids

The id of a transaction is a KSUID that says when to 4 ms, in the layout of the Rust crate
`svix-ksuid`.

- **It is 20 bytes:**

  | Bytes | Are |
  |---|---|
  | 0 to 3 | the seconds since 2014-05-13T16:53:20Z, which is 1,400,000,000 seconds after 1970, most significant byte first |
  | 4 | the milliseconds of that second divided by 4, rounded down: 0 to 249 |
  | 5 to 19 | random |

- **As text** it is the 20 bytes as one number, most significant byte first, written in base 62
  with the digits `0-9`, `A-Z` and `a-z` in that order, and with `0` before it to 27 characters.
- **Ids sort in the order of their times,** as bytes and as text. Two made in the same 4 ms are in
  no order, which does not come up: a tree has one transaction at a time.
- **An id is made** from a time and fifteen random bytes. A time before 2014-05-13T16:53:20Z, or
  after 2150-06-19T23:21:35.999Z, is `invalid-transaction-id`.
- **An id is read** from 27 characters of `0-9`, `A-Z` and `a-z`. Anything else is
  `invalid-transaction-id`, and so is text whose number is more than 20 bytes hold, or whose
  fifth byte is more than 249.
- **The time of an id** is its seconds and four times its fifth byte, in milliseconds: the time it
  was made from, rounded down to 4 ms.

## The engine

The engine makes the layers beneath it one thing: to install is to resolve what was asked for,
solve, get the packages, and begin and do a transaction. It is what a program that embeds the
library uses, and what `ops` uses.

### Getting the packages a change installs

Before a transaction begins, each package it installs is got into the tree's cache and verified.
This is of a tree that was opened to be changed: on one that was opened to read it is
`read-only`.

- **A package that is ready** is an archive that is the package asked for, whose manifest
  verifies against its publisher's trust, and whose payload holds every file the manifest
  describes, each of the size and the digest it gives. Nothing is installed from an archive
  that is not.
- **The trust** is the tree's snapshot of the publisher, looked up again where it has run out,
  as a refresh does it, and used as it is where the tree's security is `offline`. The
  certificates of the keys that signed a package, which the snapshot does not have, are looked
  up and kept before the package is verified, as a refresh does it.
- **The cache is looked in first,** for an archive of the package for any platform the tree
  takes packages of, its own first. One that is there and is ready is used, whether or not a
  repository still has the package: that is how a transaction is reversed after a repository
  has pruned what it removed. One that is there and is not ready is deleted, and the package
  is looked for as if it had not been there.
- **Then the repositories** of the trust list that are used, in the order they come, and for
  each the platforms the tree takes, its own first. The first whose copy of metadata lists the
  package, in a channel the tree takes from that repository, is where it is fetched from, into
  the cache. Nothing is refreshed to find it: it is found in the copies the tree has.
- **What is fetched and is not ready is deleted,** and is the error that said so. An archive
  that is not the one the metadata listed is `invalid-archive`, as when a repository is read.
- **A package that is in neither** is `no-such-package`.
- **What is said for each package,** in the order they were asked for: where its archive is,
  and whether it was fetched now.
- **A transaction installs from what was got,** and from nothing else: a package that was not
  got is `no-such-package` to it.

### Proposing a change, and applying it

A change to a tree's packages is proposed, and then applied. What is proposed is what is done:
there is one way to work out a change, and installing, removing and updating all use it.

- **A proposal** is what was asked for, as jobs; the policy; the transaction it reverses, if it
  reverses one; the operations, in the order they would be done; and the packages that would be
  fetched, with the size of each. It is in no database and has no id. Proposing changes nothing,
  and can be done on a tree that was opened to read.
- **What there is to install** is what the copies of metadata the tree has list: the packages of
  the repositories of the trust list that are used, in the channels the tree takes from each,
  for the platforms the tree takes. A repository's place in the trust list is the priority of
  its packages. Nothing is refreshed to propose: what the last refresh brought is what there is.
- **What a tree has to choose from is read once for a change:** the packages there are to
  install and the packages that are installed. Each name of the change is resolved in it and
  the change is solved against it, however many packages are named. A package that was given
  as a file is put in it ahead of every repository's of the same id.
- **An archive is verified by the one check wherever it is verified:** one that is in the
  cache, one that was fetched to install or to keep, and one that was given as a file. It is
  the package it is expected to be, where one is expected; the trust is made to cover the keys
  that signed it; its manifest verifies; and its payload holds every file the manifest
  describes.
- **What is installed stays as it is unless a job says otherwise:** the policy is `installed`.
  Installing one package does not bring another up to date. To update every installed package
  is the solver's `upgrade` job, which is what `update` with no names asks for.
- **A version that is named is installed.** A request to install that says a version, a release
  or a build, is a job for that version: where another build of the package is installed, it is
  replaced by the one that is named, whether that is newer or older. This is how a package is
  moved to a version that is chosen, an older one too. A frozen package is not replaced, and
  that is `unsolvable`, which says so.
- **An update names no version.** It moves a package to the best there is to install of it, and
  is never how a version is chosen. It does not move a package to an older version: where all
  there is to install of a package is older than what is installed, the package stays as it
  is. Nor does it move a package past the first repository that has it: where that repository
  has nothing newer, the package stays, whatever a later repository has. Both are as under
  Which answer is best.
- **The order of the operations.** What is installed comes first, each package after what it
  needs, and then what is removed, each package before what it needs. Otherwise they are in the
  order of their names, and so are packages that need each other.
- **Whether a package is recorded as asked for.** One that meets the requirement of an `install`
  job is. One that takes the place of an installed version is as that one was, and is asked for
  too if a job asks for it.
- **What would be fetched** is each package to install that the cache has no archive of, in the
  order they are installed. One that is in neither the cache nor a repository's metadata is
  `no-such-package`.
- **A proposal with nothing in it** is not an error. Applying it does nothing and records
  nothing.
- **A proposal is made by proposing, and read.** Nothing else makes one or changes one, so what
  is applied is what was proposed.
- **A proposal says two things apart:** whether it installs or removes no package, and whether
  it would change nothing at all. They differ for a proposal of exactly what a tree is to have,
  which may install and remove nothing and still record a package that stays anew, as asked for
  or as not. It lists those packages, in the order of their names.
- **Applying says what it did:** the transaction, or none where no package was installed or
  removed, and the packages that stayed and were recorded anew.
- **What a change does to each package** is said of a proposal and of what applying did, in the
  order of the names: the name, the version that goes and the version that comes, each with its
  build time.
  - It is the operations, folded by name: one that removes a build of a name and one that
    installs a build of it are one change of that name.
  - With no version that goes, the package is installed new. With none that comes, it is
    removed. With both, one build takes the place of another: a newer release, an older one, or
    another build of the same release.
  - Of what applying did, they are the operations of the transaction that was made, and none
    where none was made.
- **A proposal of exactly what a tree is to have** is made from requirements, which is what a
  Treefile's packages are: a package that meets each, what those need, and nothing else.
  - It is solved with only what is asked for to be there: an `install` job for each requirement,
    in order, under the policy `installed`. So what is missing is installed, what is installed
    and needed stays at its version, and what is installed that nothing asked for needs is
    removed.
  - A frozen package stays, and has to be wanted: one that neither meets a requirement nor meets
    what a wanted package needs is `frozen`. It is thawed first, or listed. A package is wanted
    when it meets one of the requirements, or meets a `depends` requirement of a wanted package.
  - Its jobs are those `install` jobs, and then a `remove` job for each name that goes and does
    not come back in another version, by name, so that the transaction says what was done.
  - A package is recorded as asked for when it meets one of the requirements, and as not when it
    does not, whatever it was before. The proposal says the names that are asked for. Once it
    is applied, that is so of what was installed already too; where there is nothing to install
    or remove, recording that is all that applying it does, and no transaction is made.
- **Reversing a transaction is proposed** as under Reversing a transaction. Whether the packages
  that stay allow it is looked at when it is proposed, with the headers of what it puts back,
  from the cache or from a repository's metadata.
- **Applying a proposal** gets the packages it installs, each verified, and then begins a
  transaction with a new id and does it. It is of a tree that was opened to be changed.
  - Nothing is recorded, and nothing is written to the tree, until every package is got.
  - While a transaction is open it is `unfinished-transaction`.
  - What the tree has become since the proposal was made is looked at when the transaction
    begins, which refuses what no longer holds.
  - Where an operation fails, the transaction is left open, as when a transaction is done on a
    tree.
- **Taking a transaction up again** gets the packages that its operations which are not done
  install, as when it was applied, and does those operations. One that is not open is
  `invalid-transaction`.

### Reading how a tree stands

What is installed and what there is to install are read together, from a tree that was opened to
read or to change. Nothing is refreshed: what there is to install is what the last refresh
brought.

- **How a name stands** is the package of the name that is installed, if one is, with whether it
  was asked for and whether it is frozen; the packages of the name that there are to install,
  the best first; and the update, if there is one.
  - **The best** is as the policy `updated` has it: one of a repository that comes first in the
    trust list, and of those of one repository a newer version.
  - **The update** is the best candidate, where it is newer than the installed package and the
    installed one is not frozen. The best is of the first repository that has the name: where
    that repository has nothing newer, there is no update, whatever a later one has. It is what
    an update would try: whether what it needs can
    be had is what proposing the update says.
  - A name that nothing is installed of and no repository has a package of is `no-such-package`.
- **Every name** that is installed, or that there is a package to install of, is listed in the
  order of the names.
- **The releases of a name** are how it stands with the builds of one release taken together,
  for a program that is to need no arithmetic on versions and to know nothing of builds.
  - **A release** is a version without its build time: major, minor, patch and pre-release. The
    builds whose versions are the same without their build times are one release.
  - **They are listed the newest release first,** in the order of versions. A pre-release is a
    release like any other: which of them a tree has to choose from is what its channels say.
  - **The builds of a release** are listed the newest first, each once. The build that is
    installed is among them though no repository has it, and one that is installed and in a
    repository is there once.
  - **The preferred build of a release** is the first of its builds among the packages there
    are to install, the best first: one of a repository that comes first, and of those the
    newer. So it is not the build that was built last, where a repository that comes later has
    that one. It is what installing the release installs. Where no repository has the release,
    and it is listed because a build of it is installed, it is that build.
  - **How a release stands** to what is installed is `installed`, for the release the installed
    build is of, `newer` or `older`. Where nothing of the name is installed, it stands no way.
  - **The update** is as for how a name stands: the best there is to install, where its
    version with its build time is newer than the installed one's and the installed package is
    not frozen. So
    another build of the installed release is an update, and the release an update would move
    to is then the installed one. With nothing installed there is none.
  - **A release is found by a version that was typed.** One without a build time names the
    release it is. One with a build time names the release that has that very build.
  - **The newest release that is at least a version** is found by major, minor and patch alone:
    neither its pre-release nor the version's is looked at, so `2.0.0-rc.1` is at least `2.0.0`.
  - A name that nothing is installed of and no repository has a package of is `no-such-package`.
  - They are worked out from plain values: the installed package of the name, if there is one,
    and the packages there are to install of it, the best first.
- **Whose a file is.** The installed package that has the file at a path, or none.
  - The path is looked for with its symlinks followed, and has to be in the tree: its path
    within the tree is looked for among what packages have there. Where no package has that, it
    is looked for as it was given, with the symlinks of the directory it is in followed and not
    its own, so that a symlink a package installed is that package's.
  - A directory is no package's here, since many may have it. A path that is not in the tree,
    and one that no package has a file at, has none. A path with nothing there is `io`.
  - **The package a program belongs to** is the one that has the program's own file.
- **Packages are found by what they are,** with a query, which is a plain value. Every
  condition of one has to hold, and a query with none matches every package.
  - **Metadata:** the header's metadata has, in a namespace at a key, one of the values that
    were given, exactly as written.
  - **Text:** it is in the package's name, written with its publisher, or in its summary or its
    description, whatever the case of the letters.
  - **What is installed** is matched by its own header, and listed in the order of the names.
  - **Searching** is of every name that is installed or that there is a package to install of,
    in the order of the names, each given as its releases. A name is matched by the header that
    describes it: that of the preferred build of its newest release.
- **The header of a name** is that of the package that is installed, or where none is, of the
  best there is to install.
- **What a package has in the tree** is the manifest of the one that is installed. A name that
  nothing is installed of is `not-installed`.

### Whose a name is

A package is named with its publisher, `a.example/formae`. A name that is given without one,
`formae`, is resolved before anything is solved. Nothing is refreshed to resolve it.

- **A name with its publisher** names that package, whether or not there is one: that is found
  out when the change is proposed.
- **A name to install** is looked for among the packages there are to install and the packages
  that are installed.
- **A name to remove or to update** is looked for among the packages that are installed, and
  nowhere else.
- **What is asked by name alone takes a name, and what may say a version takes a request.**
  Removing, updating, freezing, thawing, and reading how a name stands, its header and what it
  has in the tree take a name, with or without its publisher: there is no version to say, so
  none can be said and refused or passed over. Installing and fetching take a request, which
  is a name and a version where one is wanted.
- **Whether removing a package takes what needs it too is said by name,** keep or remove, and
  not by a switch.
- **Freezing and thawing are two things,** each of the packages that are named.
- **Where one package has the name,** it is that one, and nobody is asked.
- **Where more than one has it,** somebody chooses. A program that uses the library says who
  that is, since a library cannot ask: it is given what was asked for and the packages, in
  order. Where nobody was said, where none is chosen, and where what is chosen was not offered,
  it is `ambiguous`, which lists them. Nothing is picked by the order of the trust list.
- **Where none has it,** a name to install is `no-such-package`, and a name to remove or to
  update is `not-installed`.
- **What is chosen is not kept.** Once the package is installed, a request to remove or to
  update the name finds it, with nobody asked. To install the name again is to be asked again.
- **What is asked for becomes jobs:** to install, a requirement on the package, for any
  version, a release or a build as the request says; to remove, the name, and whether what
  needs it goes too; to update, the name. To update with no names is the one job that updates
  every installed package.

### What is outside a tree

What a refresh and a change reach outside a tree is handed to them, and this is what is handed
in where nothing else is: a publisher's trust read from DNS, and a repository reached where its
address says.

- **A publisher's trust** is read with opki, which answers only with what DNSSEC validates: its
  roots by its name, everything a snapshot holds again, and the certificates of a key by the
  key. What it is read through can be given, which is how it is tested without a network.
- **Where a publisher's repositories are** is read with opki too, from the records the
  publisher has of them, validated as its trust is. It is part of what looks up trust. What
  looks up trust and does not say how to look these up, as one that a program gives may not,
  finds no repository by its shorthand: that is `invalid-request`, which says so.
- **A repository** is reached by the kind its address is: a directory, HTTPS, or a bucket. It
  is reached with what the machine has for credentials, and no more, until credentials are
  built.
- **It is apart from the rest of the engine,** so that a program which looks nothing up does not
  carry a resolver: in Rust behind the feature `dns`, and in Go in a package of its own. A
  repository in a bucket is `invalid-repository` in a program that was built without the store
  for one.
- **The time** a snapshot was fetched is the machine's.
- **What reaches outside is three things, and each can be given apart:** what looks up a
  publisher's trust, by its name and by a key; what opens the stores that repositories are in,
  to read and to change; and what fetches a file by its URL. Whatever is all three reaches
  outside a tree, and one is put together from three that are apart, so that a program gives
  its own of one, a resolver of its own or stores of its own, and keeps the standard ones of
  the rest.
- **A client is made once for a place and used again.** The standard one keeps the clients it
  makes, each by where it reaches and whose credentials it has, and what is asked of that place
  afterwards uses the one there is: two refreshes and a fetch of one repository are one client.
  A web server is only read, and a directory and a bucket are read and changed through the same
  client.
- **A repository is changed through its operations,** and not through the objects of a store:
  making and emptying it, publishing, yanking, putting a package in a channel and taking it
  out, pruning, checking, repairing and collecting garbage. What opens the stores of
  repositories says what answers them. Unless it says otherwise, that is the repository in the
  store it is published to, which does each by reading and writing objects. A repository that
  is in no store, as one behind a server is not, answers them itself and is never made to look
  like a store. What a repository has is read the same way whichever it is: from the copies of
  its metadata that a tree keeps.

### Packages that are given as files

What is asked to be installed may be a package's archive and not a name: a file at a path, or
at a URL. It takes part in the change as a package of a repository does, so what it needs is
found, and what it cannot be installed beside is said.

- **What is asked to be installed is one of three:** a package by its name, the archive at a
  path, or the archive at a URL. They are installed together, in one proposal, whichever each
  is. Read from text: what has `://` in it is a URL, but a `file://` one, which is the file at
  its path; what ends in `.opkg` is a file; anything else is a name, with a version where one
  is said.
- **The archive of one at a URL is the engine's to keep and to delete:** whoever asks for it
  never has the file.
- **Bringing a file** reads its header, and nothing more.
  - A path, and a `file://` URL, are the file where it is.
  - Any other URL is fetched first, by what reaches outside the tree, to a place that is kept
    while Orbital is open on the tree. Over `https://`, and from a bucket with `s3://`, `gs://` or `az://`, it is
    read as an object of a repository is. A URL that has nothing is `no-such-package`.
  - What is not an archive is `invalid-archive`.
- **Proposing with files.** Each file's header joins what there is to install, ahead of every
  repository's packages, and after the jobs that were asked there is an `install` job for that
  very build of each, in the order given. The proposal says where the archive of each is, and
  does not count it among what would be fetched.
  - A package that does not run on what the tree is for is `invalid-platform`.
- **Applying.** A file is verified as a package that was fetched is: it is the package it says,
  its manifest verifies against its publisher's trust, and its payload is whole. Then it is
  copied into the tree's cache, where it is kept as any package's archive is, so that a
  transaction that removed it can be reversed without the file.
  - One that does not verify is the error, and the file that was given is left as it is.
  - **Its publisher need have no repository in the trust list.** The trust is looked up by the
    publisher's name, and kept, as for any publisher.
- **A Treefile lists no files:** it says the same to everybody, and a path does not.

### A repository of the trust list

- **A repository is named `publisher/reponame`,** and that one name is what it is known by
  wherever it is: in an address, in a shorthand, in the trust list, in what is said of it and in
  what is logged. What is not a publisher and a repository's name with `/` between, a name alone
  among them, is `invalid-repository`.
- **A repository of the trust list is had once, by its name,** and what is done to it is done
  to what was had: its entry is looked up once, by the name the list is kept by. One that the
  list does not have is `no-such-repository`. The tree is read and never changed by this, so it
  is done on a tree that was opened to read.
- **It is read where its entry says it is, and changed where the entry says it is published
  to,** which is the same place unless the entry says another. Where one that was added by its
  shorthand is, is where it is found now, and not where the entry had it last.
- **What it has** is listed one of two ways:
  - `subscribed`: what the tree takes from it. The packages its copies of metadata list, for the
    platforms the tree takes, in the channels of the entry, or in the channels every repository
    is read in where those were said: see Orbital on a tree. Nothing is fetched.
  - `all`: everything. Its metadata is fetched for every platform, as it is now, and every
    package in any channel is listed. The tree's copies are left as they are.
  - They are in the order of the platforms' names, and then as the metadata lists them, each
    with its platform and its channels.
- **Changing it:** making it; emptying it, which is asked for apart; publishing archives to it
  in channels, with it pruned to as many versions as the entry says; yanking a package; putting
  a package in a channel, and taking one from a channel, which are two things and not one with
  a switch; and keeping it in order, which is pruning, checking, repairing and collecting
  garbage. Each is as under Changing a repository.
  - What reaches outside the tree gives the store to change, as it gives the one to read. A
    repository in a directory or a bucket can be changed. One that is only read over HTTPS
    cannot, and is `invalid-repository`: its entry says where it is published to.

### Fetching a package without installing it

A package is fetched to a directory, for any platform, and is not installed. What it needs is
not fetched with it.

- **What there is** is what the repositories of the trust list that are used list now, for the
  platforms a machine of that platform takes, in the channels the tree takes from each. Their
  metadata is fetched for this, and the tree's copies are left as they are. So a package can be
  fetched for a platform the tree is not for.
- **Which package** is the best that has the name and meets what is asked: of the repository
  that comes first, and of those the newest. Where nothing does, it is `no-such-package`.
- **No archive is written over another.** An archive's name does not say whose it is, so two
  packages of two publishers may have one. Where two that are asked for would be one file, and
  where the file is there already and is another package, it is `invalid-request`, said before
  anything is written.
- **A name without a publisher** is resolved among what the tree has to install, as for any
  request, and so is not found on a tree that was never refreshed.
- **It is verified** as a package that is installed is. The trust is the tree's snapshot, or one
  looked up where that has run out, which is not kept. What was fetched and does not verify is
  deleted, and is the error.
- **Nothing of the tree is changed,** so it is done on a tree that was opened to read.

### Checking an archive that is in no tree

An archive is checked without a tree: that it is a package, that its publisher made it, and
that it is whole. The publisher's trust and the certificates of the keys that signed it are
looked up now, and kept nowhere. It is `no-signature` or `no-valid-signature` where its
publisher did not make it, and `trust-lookup` where the trust cannot be looked up.

### Destroying a tree

- **Destroying a tree** takes out the files of every package that is installed, and then the
  tree's own directory, with its database and its cache. What is in the tree's directory that
  no package put there is left, and the directory itself goes only if it is then empty. It is
  of a tree that was opened to be changed.
- **A tree that is destroyed is forgotten.** Orbital on a tree takes it out of the registry
  once it is destroyed, where the registry has it, as a tree is forgotten: where it is the
  current tree, the first of the rest is made current, and the current tree that is the only
  one is not destroyed, which is `invalid-request`, with nothing deleted. The registry is the user's, or the one that was said when the tree was
  opened. Destroying a tree beneath that, as a tree alone, does not touch the registry.
  - **Whether the tree may be destroyed is said first:** that it was opened to be changed, and
    for one destroyed with everything in it, that its directory is not `/`. A tree that may not
    be is not forgotten, and the registry is as it was.
  - **Whether it may be forgotten is said before anything is deleted, and it is forgotten
    after:** a tree that could not be destroyed whole is still in the registry.
- **Destroying a tree with everything in it** deletes the tree's directory whole, whoever put
  what is in it there. It is asked for apart, and is never the default. A tree whose directory
  is `/` is not destroyed so: that is `invalid-request`, with nothing deleted.
- **Making a tree where there is one** is `tree-exists`, unless it is asked that the one that
  is there be destroyed first.

### What is logged

What is done is also said in words, for whoever looks into what happened: in Rust through the
`log` facade, which says nothing unless the program gives it somewhere to say it, and in Go to
an `slog` logger that is given when a tree is opened, and to nothing without one.

- **At `info`:** what changed something that stays: a tree made or destroyed, its configuration
  written, the trust list changed, a transaction begun and finished, a repository made,
  published to or yanked from, and the program run again under `sudo`.
- **At `debug`:** how it went: a trust or a key's certificates looked up, what a refresh gave
  for each platform, a package found in the cache, fetched from a repository or given as a
  file, and each operation done.
- **At `warn`:** what was passed over: a repository that could not be refreshed, a package a
  repository lists that does not verify, and an archive in the cache that was not used and was
  deleted.
- **Nothing that is a secret is logged,** and the two implementations need not say the same
  words: what is logged is for people, and no program reads it.

### Saying what is being done

What opens a tree may give it something that listens. It is told each thing as it happens, in
the order it happens, by whatever does it: so a program that embeds the library and `ops` can
both show it.

- **What is said:**

  | Of | Said |
  |---|---|
  | A refresh | each repository as it is about to be refreshed, and then what refreshing it gave, or why it could not be |
  | A repository that moved | which repository, where it was last found, and where it is now: see A repository that was added by its shorthand |
  | Getting a package | that it was in the cache, once it verified; or that it is being fetched, and then that it verified |
  | A transaction | each operation as it is about to be done, and once it is done and recorded, with its place among the transaction's operations, from 1, and how many there are |

- **A package that is fetched** is said first with nothing fetched, then as its bytes come, with
  how many have come and the size of its archive, and last with all of them. Between the first
  and the last it is said no more often than every 64 KiB.
- **What listens only hears.** It cannot stop what is being done, nothing waits on it, and
  with nothing listening everything is done the same.
- **More may be said later,** and what listens takes no notice of what it does not know.
- **An operation that was done before** a transaction is taken up again is not said again.

### Treefiles

A Treefile says what a tree is to be: its platform, how it verifies, its repositories and its
packages. Applying one to a path where there is no tree makes the tree, and applying one to a
tree makes the tree be what it says. The file is all of it: what the tree has that the file does
not say is taken out.

- **It is written in Pkl** and amends `orbital:/treefile.pkl`, which each implementation carries.
  Its name is `Treefile`.

  ```pkl
  amends "orbital:/treefile.pkl"

  repositories {
    new {
      address = "https://packages.example/platform.engineering/pel"
      channels { "stable" }
    }
  }

  packages {
    "platform.engineering/formae"
    "platform.engineering/pkl@0.31.0"
  }
  ```

- **What it says:**

  | Setting | Is | Left out |
  |---|---|---|
  | `os` | `darwin` or `linux` | the machine's when a tree is made, and the tree's own after |
  | `arch` | `arm64` or `x8664` | as `os` |
  | `security` | `default` or `offline` | `default` |
  | `history` | 0 to 65535 | 5 |
  | `repositories` | the repositories, each as below | none |
  | `packages` | the packages, each `publisher/name` or `publisher/name@version` | none |

  **A repository says:**

  | Setting | Is | Left out |
  |---|---|---|
  | `address` | where it is, as a URI | it must be said |
  | `channels` | the channels the tree takes from it | it must be said, with at least one |
  | `publish` | where to publish to | nowhere else |
  | `priority` | which comes first: a lower number does | 0 |
  | `prune` | how many versions a publish keeps | 0, which keeps them all |
  | `enabled` | whether the tree uses it | `true` |
  | `fetchCredential`, `publishCredential` | the names of credentials | what the machine has |

- **It reads nothing:** not the environment, not a property and not a file. So it says the
  same to whoever evaluates it, as whichever user. It may import the schema, Pkl's own modules
  and files.
- **It may take properties:** values it is given when it is applied, so that one Treefile
  makes more than one tree. A Treefile that takes them extends the schema where another
  amends it, and declares them as the members of a class of its own, `Props` by custom:

  ```pkl
  extends "orbital:/treefile.pkl"

  properties: Props

  class Props {
    /// The channel to install from.
    channel: "stable"|"beta" = "stable"

    /// The version of formae to install. Left out, the newest.
    @Flag { name = "formae-version" }
    formaeVersion: String(matches(Regex(#"\d+\.\d+\.\d+"#)))?

    /// What the private repository is fetched with.
    @Sensitive {}
    token: String?
  }

  repositories {
    new { address = "https://…/pel"; channels { properties.channel } }
  }
  ```

  - **A member is a property.** Its name is the property's name, or the one `@Flag` gives it.
    Its type and constraints are what a value must be, what it is set to is its default, and
    its doc comment is what is said of it. `@Sensitive` marks one whose value is not shown and
    not kept.
  - **A member that is given a value is a `String`, an `Int`, a `Float` or a `Boolean`,**
    nullable or constrained or not, by its own name or another's (`UInt16`), or a union of
    string literals. Those are what a value given as text can be written as. A member of any
    other type, a listing say, has the value the Treefile gives it: it is no option, and a
    value given for it is `invalid-treefile`.
  - **The class is whichever `properties` is of.** It is found through that, and not by its
    name.
  - **The Treefile still reads nothing.** Whoever applies it asks it what its properties are,
    and writes the values into a module that amends it, each as its type is written: a string
    quoted, a number and a Boolean as they are. So the Treefile's own types say whether a value
    will do, and one that will not is `pkl`.
  - **Nothing that is given is evaluated.** A value for a number is a number and one for a
    Boolean is `true` or `false`, or it is `invalid-treefile`, and a string is written as a
    string whatever is in it. What a property is written as is told from its type alone, and
    never from the value.
  - A name that is no property of the Treefile is `invalid-treefile`.
- **A tree keeps its intent:** what the Treefiles that were applied to it said, as one. It is
  in the tree's database, and is what they evaluated to and not what they were written as:
  so a tree is made again what it is to be with nothing but the tree at hand, a Treefile
  that imports files beside it is kept as any other is, and the intent is written out again
  as one Treefile.
  - **A Treefile is applied exactly, or as a layer.**
    - **Exactly,** it is the whole of the intent, in the place of what the intent was, and
      the tree is made exactly what it says: its trust list is the Treefile's repositories,
      and what it does not list and nothing needs is removed. A repository the tree has by
      where it is and the Treefile gives by its shorthand, or the other way about, has its
      entry changed to what the Treefile says.
    - **As a layer,** it is laid over the intent, and the tree is given what it says: its
      repositories are added to the trust list, or are in the place of those of the same
      name, its packages are installed as it asks for them, and nothing is taken away.
      More than one are laid in order, each over what came of those before it. One that is
      the same as the one before it, as it was written, is recorded once: so the same
      Treefile is laid over a tree again and again, and the intent is no longer for it.
  - **How one is laid over another.**
    - A package is known by its publisher and name. One that was not said is added after
      those that were, and one that was is asked for as the layer asks.
    - A repository is known by its publisher and name. One that was not said is added after
      those that were, and one that was is replaced whole: as the layer gives it, by where it
      is or by its shorthand, whichever way it was given before. The layer is what is meant,
      as it is of everything else a layer says.
    - `security` and `history` are the layer's where it says them. So what a Treefile does
      not say of them is not said, and is not their default: where none says, `security` is
      `default` and `history` is 5.
    - `os` and `arch` are the layer's where they were not said. Where both say one and it
      is not the same, that is `invalid-platform`.
  - **With no Treefile, the tree is made exactly what its intent says,** and nothing is
    evaluated. With none and no intent it is `no-intent`, and so it is where there is no
    tree, with nothing made. A Treefile in the directory this is run from is not looked
    for: which one is applied does not follow from where one stands.
  - **Intent is what Treefiles said, and nothing else.** A package that is installed and a
    repository that is added another way are no part of it, and are taken away when the
    tree is made exactly what its intent says.
  - **The Treefiles the intent is from are kept with it,** as they were written, in the
    order they were applied: the first since the intent was last made anew, and each that
    was laid over it. With no Treefile and a value for a property, every one of them is
    evaluated again with it, each laid over those before it, and what comes of that is the
    intent, which the tree is made exactly.
    - **A file a Treefile names is kept with it:** the text of a template it gives by
      where its file is. Where it was is held, when it is written out again, to what it was
      held to when it was read: a tree's database is not taken at its word for where to
      write. Such a file is read by what applies the Treefile, which knows
      which it read, and not by Pkl: so the Treefile is evaluated again with it.
    - **One that imports files beside it cannot be evaluated again,** since the tree has
      its text and no more of what Pkl read. Whether it can is found when it is applied: its text is evaluated
      alone, with the values it was given, and where that is not what the Treefile itself
      came to, it is marked. An intent with one such is applied as it is recorded still:
      but to give it other values is `not-replayable`, and the Treefile is given again.
  - **To see what applying would do records nothing.**
  - **The intent is cleared,** and the tree has none, with what it kept for its Treefiles'
    properties gone too. The tree's packages and repositories are as they were.
  - **It is written out as a Treefile** that amends the schema and says each thing outright,
    with what the properties came to in a comment: applied to another tree, it makes that
    tree the same. A repository's `priority` and `prune` of 0, `enabled` that is true, and
    what it has not, are left out.
  - **A repository is kept as it was given.** One that a Treefile gave by its shorthand is in
    the intent by its shorthand, and never by where it was found: so a repository that moves
    does not make the same Treefile say something else, the intent is written out with its
    `name`, and applying the intent again finds the repository afresh. Those that are given
    by where they are come first in the intent, and then those that are given by their
    shorthands, each in the order they were said: the order of repositories says nothing.
- **A tree keeps the values its Treefiles' properties were given,** in the namespace
  `properties` of its database's `config`, each with its property's name, what it is written
  as, and the value.
  - **A property has the value that is given.** Where none is, it has the value the tree
    kept, and where the tree kept none, its default.
  - **The same values are given to every Treefile that is applied together,** and each takes
    those of its own properties: two Treefiles with a property of one name are given one
    value. A value by a name that is no property of any of them is `invalid-treefile`.
  - **What is kept is what they were evaluated with.** A Treefile applied exactly leaves the
    tree keeping its own alone, so one that was kept for a property it has no more is gone.
    One laid over the intent adds its own to what is kept.
  - **What each property came to is in the intent,** its default where it was given nothing,
    and as JSON where it is no `String`, `Int`, `Float` or `Boolean`: so that what reads a
    tree later knows what its Treefiles were given. A layer's are laid over those there.
  - **The value of a sensitive property is neither kept nor in the intent.** It is given
    each time, or is its default: a tree's database is for everybody to read. Where one is
    not given that is warned of each time, since it is its default whatever it was the time
    before, and nothing else would show it.
  - **What was kept can be left out,** so that what is not given is its default again.
  - To see what applying would do keeps nothing.
  - A value that was kept and does not fit the Treefile any more is refused as one that is
    given is: it is given anew, or what was kept is left out.
- **A property may be given when a tree is configured,** where it is marked `@Runtime`:
  it is then an option of configuring, as every property is one of applying.

  ```pkl
  class Props {
    /// Which channel packages come from.
    channel: "stable"|"beta" = "stable"

    /// The port to listen on.
    @Runtime {}
    port: UInt16 = 8080
  }

  config {
    ["app"] { port = properties.port }
  }
  ```

  - **The Treefiles the tree's intent is from are evaluated again** with what is given, and
    with what was given before for the rest. So what is given is held to the property's
    type, as when it is applied.
  - **Only what the tree is told, and its templates, are taken** of what they then say,
    with what the properties came to. Where anything else would differ, the packages, the
    repositories or what the tree is, that is `invalid-treefile`, which says what would
    change, and nothing is done. So that such a property changes only what templates read
    is held to, and is not only meant.
  - **A property that is not marked is not given so:** that is `invalid-treefile`. So is a
    name that is no property.
  - **What was given is kept,** as what a property is given when a Treefile is applied is:
    the tree is configured again with it where none is given.
  - **Nothing is recorded where anything cannot be written.** Every template is evaluated,
    and what would stop any of them being written is looked for, before what was given is
    kept or the intent is changed.
  - **One that is marked `@Sensitive` too is refused,** when the Treefile's properties are
    read. What is given when a tree is configured is an option of a command, which whoever
    lists what runs on the machine sees.
  - With no intent it is `no-intent`, and where a Treefile of the intent cannot be
    evaluated again, `not-replayable`.
  - To see what configuring would write with one records nothing.
- **It says the tree's own templates,** in `templates`: each for a package, by a name.

  ```pkl
  templates {
    new {
      package = "a.example/app"
      name = "server.conf"
      source = "templates/server.conf.otpl"
    }
    new {
      package = "a.example/app"
      name = "limits"
      path = "etc/app/limits.conf"
      text = "workers <%= sys.cores_usable %>\n"
    }
  }
  ```

  - **One of a name the package has a template of is in that one's place.** Its text is
    the tree's, and where it is written, and its mode and owner, are the package's but for
    what the tree says.
  - **Its mode is the permissions, and no more:** one over `0o777` is refused. The bits that
    make what is written run as its owner are a package's to set, which is signed, and a
    Treefile is not: what it writes in a tree that root owns would be root's. In the place
    of a package's template that has those bits, the tree's is written without them, where
    it says no mode.
  - **One of another name is the tree's alone,** and says where it is written. Its mode is
    `0644` and its owner `root` where it does not say. One that does not say where is
    `invalid-treefile` when the tree is configured, since which names the package has is
    known then.
  - **Each is of a package,** said with its publisher, and is written, verified and removed
    with it. One for a package that is not installed is passed over when the tree is
    configured, and that is said.
  - **Its text is `text`, or is in the file at `source`:** one of the two. A file is beside
    the Treefile or beneath where it is: where it is has no `..` in it and does not begin at
    the root. It is read when the Treefile is applied, and kept with it.
  - **Laid over the intent,** one is added, or is in the place of the one of the same
    package and name, whole: what it does not say is not said.
  - What the intent is written out as says each with its text.
  - **It does not write over what its package has:** a path the package has a directory, a
    file or a symlink at, or one beneath a file of it, or one with something of it beneath,
    is `invalid-tree` when the tree is configured. Nor do two templates write one path, of
    one package or of two: found of all of them together, before any is written.
  - **A symbolic link above where it is written is not followed:** that is `invalid-tree`.
    Where a link leads may be outside the tree, and a Treefile says any path.
  - **Where one of the tree's alone wrote is in no package,** so a package that would have
    anything there, above it or beneath it, is a `clash` with the package the template is
    of. That is from when it was written: before the tree is first configured the path is
    nobody's, and a package that takes it then is found when the tree is configured.
- **It says what the tree is told,** in `config`, by namespace: the settings that templates
  are to read.

  ```pkl
  config {
    ["app"] {
      port = 8443
      hostnames { "app.example.com" }
    }
  }
  ```

  - **A namespace a Treefile says is the Treefile's.** Applied exactly, the namespace is
    exactly what is said of it: a setting it had and is not said is gone, whoever set it.
    One that the tree's intent said before and says no more is left with nothing.
  - **Laid over the intent,** what is said is added to the namespace, and is in the place of
    what was said of the same name. Nothing is taken out of it.
  - **A namespace that no Treefile says is left as it is,** so what was set by hand under a
    name of one's own stays.
  - **`tree`, `properties` and `sys` are not said:** they are the tree's own, and that is
    `invalid-treefile`. A namespace is letters, digits, `-` and `_`, and a name may have a
    `.` too.
  - What is null is not said. A namespace with nothing said of it is the Treefile's still,
    and has nothing.
- **What it evaluates to is checked again.** A file that does not amend the schema is still a
  Treefile if it says nothing that is not known: what it leaves out is as the schema has it, but
  for a repository's address and channels. Otherwise it is `invalid-treefile`, and a value that
  breaks a rule of its own is that rule's error: `invalid-platform`, `invalid-repository`,
  `invalid-channel`, `invalid-name`, `invalid-version`. A file that cannot be evaluated is `pkl`.
  - **Where in the file the mistake is is said,** by its line and column, where the evaluator
    knows. It is never a place in the module that is written around a Treefile to give it its
    values: a value the Treefile refuses is said with the Treefile's own place, or with none.
    What is said is for a person, and is not the same in Rust and in Go, which evaluate with
    different programs.
  - `os` and `arch` are a machine's: `all` is `invalid-treefile`. Where both are said they are a
    platform, and `darwin` with `x8664` is `invalid-platform`.
  - A repository is as an entry of the trust list is, by the same rules. One that is listed
    twice, by its publisher and name, is `invalid-treefile`.
  - **A Treefile that a program made is held to the same rules** as one that was read, before
    anything is done with it: before a tree is made or changed, and before its packages are
    proposed. Nothing it lists is ever passed over, since what a Treefile does not list is
    removed.
  - **A repository is given by where it is or by its shorthand: one of the two.** Where it is
    is its `address`, and its shorthand is its `name`, `publisher/reponame`:
    `new { name = "platform.engineering/pel"; channels { "stable" } }`.
    - One that has both, or neither, is refused by the schema, which is `pkl`, and where what
      a Treefile evaluates to is read without the schema it is `invalid-treefile`.
    - A `name` that is not a publisher and a repository's name is `invalid-treefile`. An
      `address` is an address: a shorthand written as one is `invalid-repository`.
    - A repository is listed once, however it is given: one that is given by its `address`
      and again by its `name` is listed twice, which is `invalid-treefile`.
    - The rest of what a repository says is the same either way. Where one that is given by
      its shorthand publishes to is an address of that repository.
  - **A Treefile is read with nothing looked up.** One that gives a repository by its
    shorthand says the shorthand, and where the repository is is no part of what it says.
  - **A package is named with its publisher,** since a file cannot be asked whose a name is: one
    without is `invalid-treefile`. With a version it is that release, or that build. A name
    that is listed twice is `invalid-treefile`.
- **Applying it is in two parts,** as every change to a tree's packages is proposed before it is
  done.
  - **The tree and its trust list** are made to be what the file says when the tree is opened
    with the file.
    - Where there is no tree, one is made. Its platform is what the file says, and what it does
      not say is the machine's.
    - Where there is one, it is opened to be changed, with the user switched where that was
      asked for. A file that says another operating system or architecture than the tree's is
      `invalid-platform`: a tree's platform is not changed. The tree's `security` and
      `history` are made to be the file's.
    - The trust list is made to be the file's repositories, as it is made to be the
      repositories of a program that says its own.
    - A tree with a transaction open is `unfinished-transaction`, and nothing of it is changed.
  - **The packages** are proposed as exactly what the tree is to have, under Proposing a change,
    and the proposal is applied. Doing both at once refreshes the tree first. A repository that
    cannot be refreshed does not stop it: what the tree has of it is used.
- **Applying it again changes nothing,** and makes no transaction.
- **What a Treefile did to the packages is a transaction** like any other, and is reversed as
  one. What it did to the trust list and the configuration is not recorded.

### Orbital on a tree

What a program that embeds the library opens, and what `ops` opens, is Orbital on one tree. It
has what is said above as calls of one thing, and it is where a tree is found, made and opened.

- **Which tree** is one of: the tree at a path; the current tree of the user's registry; or the
  tree the program that is running is in, where its file is `<root>/bin/<name>`. Where there is
  no current tree, and where the program is in none, it is `no-tree`.
- **How it is opened.** It is begun with which tree: at a path, the current one, or the
  program's. Nothing is on unless it is asked for: a tree is opened to read, its trust list is
  left as it is, and nobody is switched to. What is said when it is opened:
  - that it is to be changed, and not only read;
  - the repositories of what is opened, which are in the place of the trust list and are
    not written to it;
  - the repositories a tree begins with, which are of making one and of nothing else;
  - that the user is to be switched, and the `sudo` to run where it is not where it is looked
    for;
  - who chooses when a name without a publisher is more than one package;
  - the channels every repository is read in;
  - what reaches outside the tree; and what the time is, where it is not the machine's.
- **The channels every repository is read in** may be said when a tree is opened: at least one,
  and none at all is `invalid-channel`. Each repository of the trust list is then read as if its
  entry had exactly these channels.
  - **Nothing is written.** The trust list keeps the channels it has, and the tree is read in
    them again the next time it is opened without this.
  - **It holds wherever what the repositories have is read:** how a name stands, its releases
    and searching; resolving a name; proposing and applying a change; fetching a package without
    installing it; and what a repository has that the tree takes.
  - **It does not change publishing,** and a refresh is as it was: the metadata a tree keeps is
    of every channel.
- **The repositories of what is opened** may be said when a tree is opened: each by where it
  is, as an entry of the trust list is, or by its shorthand. They are then the tree's
  repositories, all of them, and a list with none in it is no repository at all. This is how
  a program that embeds Orbital says, each time it runs, where packages come from, whatever
  the tree has stored.
  - **The trust list is not considered.** It is not read for what there is to install, is not
    added to what was said, and is not written: it is as it was when the tree is closed,
    whether the tree was opened to read or to be changed. Opened again without this, the
    tree's repositories are the trust list's, as before.
  - **It holds wherever the tree's repositories are read:** how a name stands, its releases
    and searching; resolving a name; proposing and applying a change; getting the packages a
    change installs, and putting right what is wrong in a tree; fetching a package without
    installing it; a repository by its name, what it has, and publishing to it; what is listed
    as the tree's repositories; and a refresh, which refreshes these and no other.
  - **The channels every repository is read in** are read in the place of theirs, as they are
    in the place of those of the trust list's entries.
  - **What the tree keeps of them is cache, and only cache,** by the repository's publisher
    and name, as under The cache:
    - the copies of its metadata, each with which version it is, which a refresh brings. A
      tree that is opened to read with the same repository later, with no network, has what
      the last refresh brought;
    - where it was last reached, which a tree that was opened to be changed keeps when it
      opens the repository's store. Where that is not where the cache said, or the cache said
      nothing, it forgets which version of the repository's metadata its copies are, and the
      metadata is read whole: the copies may be of another place;
    - the trust snapshot of its publisher, which is kept where every publisher's is;
    - the archives of packages, as always.
  - **What the cache has of a repository that was not said is neither used nor deleted,**
    but by cleaning the cache: see The cache.
  - **One that is given by its shorthand** is found as one that was added by its shorthand
    is, and is an entry that says so, with where it was found.
    - One the cache says where it was last reached is there, and nothing is looked up to open
      the tree. Where it is now is found when the tree next opens its store, by the tree's
      security: looked up with `default`, and where it was last reached with `offline`.
    - One the cache says nothing of is looked up when the tree is opened, opened to read too,
      and what cannot be found fails the opening with what adding it would:
      `no-such-repository`, `invalid-repository` or `trust-lookup`. With `offline` it is
      `invalid-request`. For a tree that is made it is found before the tree is.
    - One that has moved is said to have, as always. A tree that was opened to be changed
      keeps where it is now in the cache, and a tree that was opened to read keeps nothing.
    - An entry that says it was added by its shorthand is the same: the address it has is
      where it was last found, until the cache says another.
  - **A repository is said once,** by its publisher and name, and each is what an entry may
    be: otherwise `invalid-repository` or `invalid-channel`, before a tree is opened or made.
  - **A tree is not opened with a Treefile and these,** which is `invalid-request`: a
    Treefile says the trust list, and it is written.
  - **The trust list is not changed through a tree that was opened with them:** adding a
    repository to it, changing one and taking one out are `invalid-request`.
  - **A tree that is made** begins with the repositories it is said to begin with, or with
    none, as under Making a tree. The repositories of what is opened are not what it begins
    with: they are the repositories of the tree that making it gives, open.
  - **What is installed says nothing of where it came from:** a package is recorded with its
    header and what it has in the tree, and no repository. So one that came from a repository
    that is not in the trust list is listed, verified, configured, frozen and removed as any
    is, whatever repositories the tree is opened with. To update it, or to fetch its archive
    again where the cache does not have it, a repository that has it is among those the tree
    is opened with: otherwise it stays as it is, as a package that no repository lists does.
- **What reaches outside the tree need not be said.** Without one, nothing is made to reach
  outside until something is asked that has to, so what only reads a tree needs no network and
  no resolver: what is installed, what there is to install, the trust list, the transactions,
  and what the tree takes from a repository. The first thing that has to reach outside makes
  the standard one, which reads DNS and reaches a repository where its address says. An
  implementation that was built without it says `invalid-request` then, and that one is to be
  given.
- **Making a tree** makes it with a configuration and opens it to be changed. The repositories
  it is said to begin with are its trust list, and without them it has none: this is where
  `ops` gives a new tree the default ones.
  - **They are of making a tree and of nothing else.** A tree that is there does not begin:
    opening one with any of them is `invalid-request`, opened to read or to be changed, and
    nothing of it is changed. None at all asks nothing.
  - A tree that is made or opened with a Treefile has the Treefile's, and not these.
- **Whose the trust list is:** the tree's. Opening a tree never changes it.
  - It is changed by what is asked: adding a repository, changing one and taking one out,
    and a Treefile, which says all of it.
  - A program that embeds Orbital and has repositories of its own for a tree does not keep
    the trust list in step with them: it says them each time it opens the tree, as the
    repositories of what is opened, and the list is neither read nor written. There is no
    other way to say a tree's repositories when it is opened: nothing makes the trust list be
    what a program says each time a tree is opened.
- **Switching user** is of a tree that is opened to be changed, and comes before it is opened.
  - **A user on a tree that root owns:** the program is run again as
    `sudo PEL_NO_BANNER=true <the program> <the tree, as the program names one> <the arguments
    it was run with>`, in the place of the one that asked, with no shell between. The program
    is its own file, with symlinks followed. What follows the opening runs once, as root. See
    "The registry of trees" for what is run again and the registry.
    - `sudo` is looked for in `/usr/bin`, `/bin`, `/usr/local/bin`, `/opt/homebrew/bin` and
      `/run/wrappers/bin`, and not on `PATH`, or is the one that was named. Where there is none,
      it is `privileged`.
    - Nothing of the environment is asked to be carried but `PEL_NO_BANNER`, which tells a
      program that printed its banner not to print it again.
  - **Root on a tree that a user owns** becomes that user, and then opens the tree.
  - Where it was not asked for, these are `privileged` and `not-owner`, as opening a tree gives
    them.
- **What it does:** is opened with a Treefile, and proposes and applies its packages, as under
  Treefiles; proposes installing, removing, updating and reversing, and applies a proposal;
  installs, removes and updates, which are those two together; lists the transactions, shows one, says which is open, takes one up again and closes one; reads what is installed,
  how every name stands, how one stands, the releases of a name, whose a file is and the package
  the program belongs to, the packages a query finds, a package's header and what it has in the
  tree; refreshes; freezes and thaws; cleans and clears the cache; and lists, adds to, changes and
  takes from the trust list.
  - What is asked for by name is resolved as under Whose a name is, with whoever was said to
    choose.
  - What changes the tree is `read-only` on a tree that was opened to read.

## The command line

`ops` is the engine, asked from a terminal. It is a crate of its own beside the library, so that
a program which embeds the library does not carry what a terminal needs. It decides nothing the
engine does not: what it is asked is parsed, done by the engine, and said back.

- **Which tree.** The one `--tree` says, or `OPS_TREE`; or the tree `ops` is in; or, for an `ops`
  that is in no tree, the current tree of the user's registry: see "The registry of trees". A
  command that changes a tree opens it to be changed, as whoever it is changed by: on a tree that
  root owns, it runs again under `sudo`, by its own file, and so in the same tree.
- **What is said, to whom.** What a command found or did goes to standard output: as text for a
  person, or with `--json` as one JSON value, on one line, for a program. What is said along the
  way, progress and warnings and what is logged, goes to standard error, so that standard
  output is the answer and nothing else.
  - **The JSON a command says has the same keys every time,** whatever it found. A value there
    is none of is `null`, and a list or a map with nothing in it is `[]` or `{}`: no key is
    left out, and no key is named for what happened. So a program reads a key without asking
    first whether it is there. This is of what `ops` says, and not of what is stored: a
    manifest leaves out a field that is absent, as "Writing" has it, since what is signed is
    written one way.
  - **An error** is said on standard error as `error: ` and what the engine says of it. With
    `--json` it is said on standard output, as
    `{"error": {"code": …, "message": …, "hint": …}}`, where the code is the error's own, as
    the library has it, and the hint is `null` where there is none.
  - **What to do about an error is said apart from what went wrong.** The message of an error
    says what went wrong, and nothing else. The hint is of the kind of error: each code that
    has one has the same one wherever the error was raised, and the library says it, of an
    error or of a code. The codes and their hints are `testdata/vectors/hints.json`, which
    both libraries are held to. A code that is not there has none.
    - A hint is a clause, as a message is: no capital, and no full stop.
    - `ops` says its own hint where it has one, which names its commands and flags, and else
      the library's. It says it on a line of its own: `hint: ` and the hint, under the error.
    - A message that is of one case of a code that has many, and says what to do in it, still
      says so itself: a hint is of every error of its code.
  - **`-v`** says what is done, and `-vv` how.
  - **What is said to a person at a terminal is laid out to be read,** and what is said to a
    pipe or a file is plain and stays as it is: what reads it does not have it changed under
    it. Standard output and standard error are each taken as what they are.
    - **To a pipe:** a table is columns with two spaces between under headers as they are, a
      version is whole with its build time, an id is whole, and what is being done is a line
      for each thing. An error is `error: ` and the message, a warning `warning: `, a note
      `note: `, each on one line.
    - **To a person:** a table has no borders: it is two spaces in, with three between
      columns and its headers in capitals and faint. A version is said as its release, with
      the day it was built beside it where that matters; the whole version is in `--json`, in
      what is piped, and with `--builds`.
    - **A change is said as what it does to each package:** under `Install`, `Update` and
      `Remove`, a row each, with `+`, `↑` or `↓`, and `−`. A package that moves to another
      version is one row with both, and not one that installs and one that removes. Then
      what would be fetched.
    - **What is being done is shown as it is done, and gives way to a line that says it was
      done:** a spinner while a repository is refreshed, a bar for each archive that is
      fetched with how much has come, how fast and how long is left, and a spinner for each
      package that is put in or taken out. A step that finished is `✓`, what it was, and how
      long it took.
    - **A message is a headline and what follows it:** `✗ error`, `! warning` or `○ note`,
      then what the message says up to its first `: `, and the rest in under it, wrapped.
    - **A mark has a word:** `✓ ✗ ↑ ↓ − ● ○ →` are `ok x ^ v - * o ->` where the terminal's
      locale does not say it takes UTF-8. One that says nothing is taken to.
    - **Color never says a thing alone.** Green is what was done or is installed, red what
      failed or is removed, yellow what is to be noticed, cyan what is new, and faint what is
      of less weight. Each has a mark or a word too, and with `NO_COLOR` set the layout is the
      same without it.
    - **Help is laid out by `ops`, as a table is,** and not by what reads the command line:
      `--help` and `-h` say the same, on every command, and so does `ops help`. First what
      the command does, at whatever length it is said; then `USAGE`, `ARGUMENTS`, `OPTIONS`,
      the options under a heading of their own, and `COMMANDS`. On `ops` itself the commands
      come first, under what each is for, then its options as one section, and `EXIT STATUS`
      last.
      - A heading is in capitals and faint. A row is two spaces in, with three between what
        is named and what it does, which is wrapped beside the name and never under it. A
        short option is always in the same place, so that long ones line up.
      - What is typed as it is, a command or `--channel`, is bold, as a name is. What stands
        for something to be given, `<CHANNEL>`, is faint.
      - What else there is to know of an option is faint, each on a line of its own under
        what it does: `default: `, `env: `, `values: `. What its help says in brackets,
        `[default: the tree's]`, is said there too, once.
      - It is as wide as the terminal, and no wider than 100; 80 where there is none. To a
        pipe, or with `NO_COLOR`, the text and the layout are the same and nothing styles
        them: help is not what a program reads.
      - An error of the command line is still said by what reads it, `error: `, the usage and
        where to look, styled to agree: bold for what is typed, faint for what is given, and
        red for `error:`.
- **What is asked.** A command that changes a tree's packages shows what it would do and asks
  before it does it. So does one that deletes what cannot be had back: destroying a tree,
  emptying a repository, yanking a package.
  - **`-y`, `--yes`** answers yes to whatever would be asked, on every command.
  - **Where nobody can be asked,** because there is no terminal or `--json` was said, a command
    that would ask does nothing and fails, and says that `--yes` goes on. Nothing is ever
    taken for a yes.
  - **A name that is more than one package** is asked about the same way: with nobody to ask,
    it is the engine's error, which lists them.
- **How keys are checked, for one run.** `--security`, on every command, is `default` or
  `offline`, and is how publishers' keys are checked for that run in the place of what the
  tree's configuration says. Nothing is written.
  - `offline` for a tree that is `default` uses the trust the tree has, however old it is, and
    is warned of each time: keys that have run out or were withdrawn are not found out.
  - There is no environment variable for it: it is said each time, so that it is never left on
    without being seen.
  - What the tree is to say from then on is set with `cfg set tree.security`.
  - In the library it is said for what is opened, as the channels are.
- **How it ends.** With 0 where what was asked was done; with 1 where it was not; and with 2
  where the user was asked and said no, or the command was not one `ops` takes. The help of
  `ops` says so.
  - **A command that looks for what is wrong,** as `repo verify` does, says what it found as its
    answer, once, and ends with 1 where it found something: no error is said after it, so
    that with `--json` standard output is still one value.
- **A tree to destroy is said one way.** `tree destroy` takes a name, or the tree `--tree`
  says, and both on one command line is refused. A name that is given is the tree, whatever
  `OPS_TREE` says: what is in the environment never takes the place of what was typed. What
  is asked before it is destroyed says what will be deleted, however the tree was said.
- **What is asked is asked where there is something to lose:** `tree init --force` asks only
  where a tree is there, and `keypair remove` asks before it deletes a key.
- **A Treefile on standard input, `-`, is read once and is there to be read again.** `ops`
  may run itself again under `sudo`, for a tree that root owns, and what runs again reads the
  Treefile itself from the same standard input. So what was read is put back on standard
  input, at its start, for whatever is run next.
- **`apply` and `plan apply` take the Treefile's path, or none,** which is the Treefile the
  tree keeps. With none, `apply` says that it applied the tree's own, so that nobody takes
  it for one they have been editing. As JSON both say which, as `treefile`: its `path`, and
  `from_tree`, whether it is the tree's own. `tree upgrade` takes a path, which is `Treefile` where
  none is said, since a tree of Orbital 0.2 keeps none: and the tree it becomes keeps it.
- **A Treefile's properties are options of the command that takes it:** `apply`,
  `plan apply` and `tree upgrade`. The Treefile is read before the command line is, the one
  the tree keeps where none is named, and each
  property is an option of its name, with what the Treefile says of it as its help:
  `ops apply --channel beta`, and `ops apply --help` lists them.
  - A Boolean said alone is true: `--plugins`, or `--plugins=false`.
  - **A property with the name of an option the command already has is an error,** and
    nothing is done: it is renamed, or given another name with `@Flag`.
  - `--reset-properties` leaves out what the tree kept.
  - A Treefile that cannot be read adds no options, and the command says why it cannot.
- **What a tree keeps is shown and changed by hand** with `cfg show`, `cfg set
  NAMESPACE.NAME VALUE` and `cfg unset NAMESPACE.NAME`. The namespace is what is before the
  first `.`, and both are letters, digits, `-`, `_` and `.`.
  - `cfg show` shows all of it, `cfg show NAMESPACE` one namespace, and `cfg show
    NAMESPACE.NAME` one value, which is said alone so that a script can take it. One that is
    asked for by its name and is not set is an error; a namespace with nothing in it is
    not.
  - **In `tree` it is what the tree itself is,** under A tree's configuration: it is held to
    what a tree may be, and `cfg unset` makes a setting what a new tree has. `cfg show`
    always has all four, whether or not the database says them yet.
  - In `properties` it is the value of a Treefile's property, used the next time a Treefile
    is applied without that option: so a tree's values are changed without a Treefile at
    hand, and one that is unset is its default again.
  - **What a value is** is what `--type` says, and it is then held to be that. Without, it is
    what it was set as before where the value is still that, and otherwise what it looks
    like: an integer, a Boolean, a number, or a string. For a property this is a record
    only: when a Treefile is applied, the Treefile says what its properties are.
  - Unsetting what was not set is no error, and says so.
- **A tree is looked at and put right** with `tree verify` and `tree repair`, each for every
  installed package or for those named. `tree verify` fails with status 1 where anything
  differs, as `repo verify` does, and `tree repair` where anything could not be put right.
- **A tree of Orbital 0.2 is upgraded where it is,** with `tree upgrade` and a Treefile.
  - It keeps every package it has. Its repositories are made the Treefile's, and those it
    had are not carried over: a repository of the old format is at another address.
  - A repository the Treefile gives by its shorthand is found as it is for a tree that is
    made from the Treefile, by the same lookup, before anything is staged or changed: one
    that is not found stops the upgrade with what adding it would give, and the tree is as
    it was. Its entry is one that was added by its shorthand, and the records that were
    looked up are not looked up again to make the upgrade ready. No intent is recorded, as
    none is for any upgrade.
  - Each package is recorded as this orbital records one, with every file read where it is
    in the tree: what is recorded is the digest and the size of what is there. Every package
    is recorded as asked for.
  - What an update needs is fetched and verified before anything of the tree is changed, and
    what fails until then leaves the tree as it was. Then the tree's own directory is put in
    place, with what the old orbital kept left beside it as `.ops-v2`.
  - Then every package is updated, and what the Treefile lists and the tree does not have is
    installed. Nothing is removed for not being listed: it is not an `apply`.
  - A tree that is this orbital's already is said to be, and nothing is done.
- **A repository's entry is changed** with `repo set`: its channels, where it is published
  to, its place among the repositories, how many versions are kept, and whether it is used.
  What is not said stays as it was.
- **`status`** says the package, once, and lists its releases under it, a row for each, the
  newest first: the release, the summary of its preferred build, whether it is installed, or frozen, and which one an
  update would move to. With `--builds` it lists every build, each with its build time. With
  `--json` it says the releases, each with its preferred build, how it stands and its builds,
  with what is installed, whether it is frozen, and the update; and with `--builds`, every
  build too.
- **`install` with a version installs that version,** in the place of the build that is there,
  whether it is newer or older: `ops install name@1.2.0` is how a package is taken back to
  `1.2.0`. `update` takes no version.
- **`plan`** previews what a change would do without modifying the tree: installing,
  removing, updating, applying a Treefile, configuring templates, or reversing a transaction.
  It opens the tree read-only.
- **A repository is made by where it is to be,** with `repo init` and an address, which needs no
  tree: a repository is somebody's before it is any tree's. It is made by its name too, for one
  of a tree's, where the tree's entry says it is published to.
  - One that is there already is `repository-exists`, and is left as it is. With `--force` it
    is emptied instead, after asking: everything in it is deleted, and it is a repository with
    nothing in it. This is the only command that empties a repository.
  - What is in a store that is no repository is never deleted, forced or not.
- **A repository is cleaned with one command,** `repo clean`: each platform is pruned, and then
  the archives that no metadata lists are deleted, those that were last written a day ago or
  more. It is pruned to the count the tree's entry says, or to the one said with `--keep`,
  where 0 keeps everything. `publish` takes `--keep` too, for that publish alone, and
  `repo add` takes it for the count the entry is to say. The library has pruning and deleting
  what is unlisted as two functions.
- **What makes a tree** registers it under a name, and makes it the current tree where there is
  none.
  - **Nothing that makes or registers a tree makes current one that is for another platform**
    than the machine's: `tree init`, `--empty` or not, `tree add`, `apply` for a tree it
    creates, and `tree upgrade`. Each says so in the same note, which names
    `ops tree switch NAME`, and the line for the `PATH` is not said of it. `tree init` says
    whether the tree is the current one as `current`. `apply` and `tree upgrade` say what
    was changed, and nothing of the registry, so they have no such key. `tree switch` is not
    changed: it warns of a tree that has no `ops` in it, and of nothing else.
  - **`setup.sh` makes the tree it made current itself,** with `tree switch`, after `apply`:
    so a tree it makes for another platform, which only a Treefile of the user's says, is
    made current on purpose where the script has an `ops` it can run, as it was. Where the
    script keeps the user's registry out of it, the note is not passed on, as the line for
    the `PATH` is not.
- **`tree init` makes a tree that is ready to use,** and `tree init --empty` one with nothing
  in it.
  - **Ready** is with the default repository and with `ops` itself installed from it. The
    repository is `platform.engineering/pel`, added by its shorthand, so that it is found by
    its publisher's records and the tree follows it, on the channel `stable`. The package is
    `platform.engineering/orbital`, the newest the repository has for the tree's platform.
    These three are what `setup.sh` gives the tree it makes, and `ops` says them in one place.
  - **The tree's platform is the one `--os` and `--arch` say,** and the package is that
    platform's: installing runs nothing, so a tree for another platform is made ready on
    this machine as one for this machine is. The `ops` in it is not one this machine runs,
    so the tree is not made the current one: see "What makes a tree" above.
  - **No intent is recorded.** It is a repository added and a package installed, as
    `repo add`, `refresh` and `install` would do, in one transaction that is reversed as any
    is. It is not a Treefile applied: `setup.sh` applies one, and the tree it makes has that
    as its intent. So `ops apply` with no Treefile has nothing to apply on a tree that
    `tree init` made.
  - **Nothing is asked:** the command was asked to do this. `--force` still asks before a
    tree that is there is destroyed.
  - **All of it, or no tree.** Where the repository is, is looked up before anything is made,
    and before a tree that is there is destroyed for `--force`: one that is not found, or
    the security `offline`, which looks nothing up, stops it with nothing touched. What fails
    after that, the refresh or the install, has the tree taken away again, and nothing is
    registered: a name is registered only for a tree that was made ready. A repository that
    cannot be refreshed stops it, though it does not stop a `refresh`: the error is the one
    the refresh kept, with its code.
    - **What is taken away is what the command made, and no more:** the files of what was
      installed, the tree's own directory, whatever else has come to be in the tree's
      directory since the tree was made, and the directories that were made to put the tree
      in, each only where it is empty. A directory that was there before stays, with what it
      had.
    - **With `--force`, the tree that was there is gone,** as was asked and confirmed: what
      no package put in its directory stays, and the registry is as it was, so the name it
      had is still its directory's, and the command run again makes the tree under it.
    - **The error is the one that was met,** with its own code. Its hint is `ops`'s: that no
      tree was created, and that `--empty` creates one and needs no network.
  - **What is said** is what `install` says, the progress and the change, then the line
    `tree init` always said, and the line for the `PATH` where it is said. With `--json` it is
    one value: `name`, `path` and `platform`, as always, with `current`, whether the tree is
    the current one, `repository`, which is the entry as `repo add` says one, and
    `installed`, which is what `install` says.
  - **`--empty` makes a tree with no repository and no package,** and reaches nothing: it
    has no repositories until one is added. It is what `tree init` did before it made a tree
    ready: for this machine's platform it makes the same files and says the same to a
    person, to the byte. Its JSON has the same keys as a tree that is made ready has, as
    every command's does, with `repository` and `installed` `null`.
  - **The tests of `ops` reach no network,** so a build that is made to be tested reads
    `OPS_TEST_DNS`: a file of TXT record sets, as JSON, that `tree init` and `tree upgrade`
    take for DNS. A release build has none of it, and there is no option for it.
- **Signing keys** are the user's, in the user's key store, and never a tree's. An archive is
  signed with the key of the publisher its header names.
- **What is built** takes what is in `dist` beside its Opkgfile, laid out as it is to be in a
  tree, unless it is said where.

### Programs that are fetched before there is an `ops`

A package is opened by `ops`. What gets `ops` itself, `setup.sh`, has no `ops` yet, so the
program it fetches is published as a file on its own, with its signature in the publisher's DNS,
where a script can find it and check it. `ops bootstrap` publishes such a program. It is for
`ops`, and for any other program that has to be had the same way.

- **What `setup.sh` makes a tree from,** where it is given no Treefile, is a Treefile of its
  own: the repository `ops` is installed from, and the package. The repository is
  `platform.engineering/pel`, by its shorthand, unless another is said. What is said with
  `://` in it is an address and is written as the repository's `address`, and anything else
  is a shorthand and is written as its `name`. So the program that is fetched looks the
  publisher's records up to make the tree, as it looks up the publisher's trust, and a tree
  that is made this way follows the repository where its publisher moves it.
- **Where a program is put.** Under a place that is said, at `<platform>/<name>@<version>`:
  `linux-arm64/ops@1.4.0`. A release adds a program beside the ones that are there, and nothing
  that is published is ever written over: what a signature points at does not change under it.
- **Which platform a program is for is read from the program:** an ELF file is for Linux and a
  Mach-O file for macOS, and each says its processor. A file that is neither, or is for more than
  one processor, is refused unless its platform is said.
- **Its version** is said, or is `VERSION` in the environment, as a build's is. It is a plain
  `major.minor.patch`, with or without a `v` before it, so that a script can compare versions as
  three numbers.
- **Where it is fetched from** is said, or follows from where it is put: a bucket that is named
  for the host that serves it, `s3://hub.example/get` or `gs://hub.example/get`, is fetched from
  `https://hub.example/get`, and a container, `az://account/container/get`, from
  `https://account.blob.core.windows.net/container/get`.
  What was taken for it is said before anything is published.
- **Its signature** is made with the publisher's key in the user's key store, the key packages
  are signed with, and published at `<name>._sig._opki.<publisher>` with opki, with where the
  program is fetched from and the tags `ver`, `os` and `arch`. The publisher is the one whose
  key is kept, where there is one, and is said otherwise.
- **The order.** Every program is put where it is fetched from, and then the signatures of all
  of them are published in one change. So a record never points at a program that is not there.
- **Old versions are withdrawn** where a number to keep is said: every version older than the
  newest that many. Their records go first, and then the programs.
- **What is published is listed** from DNS, validated as every lookup is, and a version is
  withdrawn by its name and version.
- **Only Route 53** is published to, which is the one provider opki has. A publisher whose
  domain delegates its records is not handled yet.

The commands:

| Area | Commands |
|---|---|
| packages | `install`, `remove`, `update`, `apply`, `plan`, `fetch`, `freeze`, `thaw`, `list`, `status`, `info`, `contents`, `refresh` |
| configuration & intent | `configure`, `cfg show`, `cfg set`, `cfg unset`, `intent show`, `intent clear` |
| trees | `tree init`, `add`, `list`, `switch`, `forget`, `destroy`, `verify`, `repair`, `upgrade` |
| transactions | `transaction list`, `show`, `retry`, `abandon`, `reverse` |
| cache | `cache clean`, `clear` |
| tree repositories | `repo add`, `set`, `remove`, `list`, `contents` |
| repository management | `repo init`, `clean`, `verify`, `repair`, and `publish`, `yank`, `channel add`, `channel remove` |
| archives | `opkg build`, `sign`, `info`, `contents`, `extract`, `verify` |
| signing keys | `keypair import`, `list`, `remove` |
| bootstrap binaries | `bootstrap publish`, `list`, `remove` |
| CLI version | `version` (a subcommand, not a global flag) |
