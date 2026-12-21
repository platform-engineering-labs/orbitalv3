# Changelog

Notable changes to orbital, newest first. Versions follow [semantic versioning](https://semver.org);
while the version is 0.x, a minor release may change the API.

## Unreleased

Orbital is released when every layer is done. So far there is the model, as a Rust library. It is
the first layer of the rewrite of
[Orbital](https://github.com/platform-engineering-labs/orbital) and reads nothing written by the Go
version before it. There is no command line yet.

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
