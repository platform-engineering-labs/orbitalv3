# Changelog

Notable changes to orbital, newest first. Versions follow [semantic versioning](https://semver.org);
while the version is 0.x, a minor release may change the API.

## Unreleased

Orbital is released when every layer is done. So far there are the model and the archive, as a Rust
library. They are the first layers of the rewrite of
[Orbital](https://github.com/platform-engineering-labs/orbital) and read nothing written by the Go
version before it. There is no command line yet.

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
