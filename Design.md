# Design

The rules of Orbital, tightly enough that the Go implementation,
[orbital-go](https://github.com/platform-engineering-labs/orbital-go), behaves the same. The test
vectors in `testdata/vectors` pin them. This document grows a layer at a time; [docs/Plan.md](docs/Plan.md)
lists the layers.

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
- **A platform** is `os-arch`: `linux-x8664`, `darwin-arm64`, `all-all`. All nine pairs are valid.
- **A host** is a platform with neither part `all`.
- **A package for platform P runs on host H** when P's operating system is `all` or H's, and P's
  architecture is `all` or H's.
- **The platforms a host accepts,** most specific first: `os-arch`, `os-all`, `all-arch`,
  `all-all`.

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

### Actions

An action is one thing a package contains.

| Type | Fields, in order |
|---|---|
| `Dir` | `path`, `owner`, `group`, `mode` |
| `File` | `path`, `owner`, `group`, `mode`, `digest`, `offset`, `csize`, `size` |
| `SymLink` | `path`, `owner`, `group`, `target` |
| `Signature` | `v`, `alg`, `key_id`, `signed_at`, `header`, `manifest` |

- **`digest`** is the digest of the file's contents, in opki's form: `sha512:` and 128 lowercase hex
  characters. An empty file has the digest of no bytes.
- **`offset`, `csize` and `size`** are where the file's contents sit in the package's payload, how
  many bytes they take there, and how many bytes the file has. Each is a whole number that fits in
  64 bits unsigned.
- **The fields of a `Signature`** are described under Signatures.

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

- **Paths are unique.** No two of the `Dir`, `File` and `SymLink` actions have the same path.
- **Paths nest only under directories.** When one action's path is a prefix of another's, ending at
  a `/`, the first is a `Dir`. A package cannot put a file beneath one of its own files or symlinks.
- **One signature per key.** No two `Signature` actions have the same key id.
- **Actions have one order:** the `Dir`, `File` and `SymLink` actions by path, compared as bytes,
  followed by the `Signature` actions by key id.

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
| `unsupported-version` | a header or manifest is of a format version other than 1 |
| `no-signature` | there is no signature to verify |
| `no-valid-signature` | no signature verified |

A name's publisher, a digest and an envelope are opki's, and a failure in one of them has opki's
code: `invalid-domain`, `invalid-digest`, `envelope` and so on.
