# Dependency resolution with osat

Historical design notes for building the solve layer on
[osat](https://github.com/platform-engineering-labs/osat) (and
[osat-go](https://github.com/platform-engineering-labs/osat-go) for the Go port). Written on
2026-12-19 from a reading of the Go implementation this rewrite replaces
([orbital](https://github.com/platform-engineering-labs/orbital), `opm/solve` and
`ops/pool.go`), which used `github.com/zps-io/sat`. File names and line numbers below refer to
that repository at commit `27f9766` on its `orbital-v2` branch.

> **Historical note:** The solve layer was implemented on 2026-12-22. The authoritative rules
> are in [Design.md](../Design.md#solving), which takes precedence wherever the two differ.
> The open questions listed below have since been decided and recorded in
> [Plan.md](Plan.md#layer-4-solve).

## Why

The old solver enumerates every satisfying assignment, and the Go orbital then sorts them to
pick one. Every variable left free by the clauses doubles the number of solutions, making the
work exponential in the number of optional packages. `osat` instead returns a single best
solution under a caller-supplied preference order, guaranteeing that Rust and Go return the
exact same answer.

## What `osat` does

- The caller provides variables, clauses, and an ordered list of preferred literals.
- It returns the single best model in that order: the first preference is satisfied if any
  solution can satisfy it, then the second given the first, and so on. Variables without a
  preference default to false unless required.
- When no solution exists, it returns an unsatisfiable core: a minimal subset of clause
  indexes that cannot hold together.
- `solve_with` accepts a decision limit and returns `Limit` if the search budget runs out
  (`SolveWith(osat.MaxDecisions(n))` in Go).
- It knows nothing about packages. Orbital maintains the mapping from package ID to variable
  and from clause index back to the job, dependency, or conflict that produced it.

The exact solver semantics are documented at the top of `osat`'s `src/lib.rs`.

## Decisions already made

- **Lexicographic preference, not count-based.** When not every package can be at its newest
  version, the highest-ranked name gets its newest possible version, then the next, and so on.
  Maximizing the total count of newest packages was considered and left for a possible second
  policy later.
- **The default policy keeps packages as up to date as possible.** Installed versions get no
  special priority; they are ranked by version like any other candidate. "Prefer installed" is
  the alternative policy (same clauses, different preference order).
- **Frozen is a hard constraint, not a preference.**

## The encoding to build

One variable per package ID (`name@version`), as before.

Clauses:

- **Install job:** one clause listing every candidate that satisfies the request. Do not
  pre-pick one with `SelectRequest`; choosing the newest installable version requires letting
  the solver fall back to an older version when the newest cannot be installed. This is an
  intentional behavior change (previously that case failed).
- **Dependency:** `¬pkg ∨ candidate ∨ candidate ...` over the candidates that actually satisfy
  the requirement.
- **Conflict:** `¬pkg ∨ ¬candidate` for each conflicting candidate.
- **One version per name:** pairwise `¬a ∨ ¬b` across all versions of a name. Previously this
  was only added per requirement (`solver.go:112`); see the bugs below.
- **Frozen package:** a unit clause asserting that this exact version stays installed.
- **Installed packages stay installed:** for each installed name not targeted by a remove job,
  a clause asserting that some version of it remains present. Without this, an installed
  package with no dependents would be dropped because unlisted and "avoid" preferences pull
  toward not installed.
- **Remove job:** `¬pkg`, plus whatever is decided for its dependents (previously they were
  removed too via `addRmClauses`).
- **Installed packages' own dependencies** must also be encoded as clauses so a solution
  cannot break something already installed.

Preference order:

- Rank the names: requested packages first, then the rest in dependency order from them. For
  upgrades, packages nothing else depends on come first.
- Within each name, list candidates worst-first, each preferring false (`negative()`). The
  best candidate then becomes true only when required, and nothing unneeded gets installed.
- Which candidate counts as "best" depends on the policy: newest version by default, or
  installed version first under the alternative policy.

Reading the answer back:

- **Model:** true and not installed means install; true and installed is a no-op; false and
  installed means remove. The Go `Solution` type and its `Graph()` operation ordering are
  unaffected by the solver change and serve as a good model for the Rust side.
- **Core:** map clause indexes back to their sources to explain failures (for example,
  "A needs `x >= 2`, but `x@1` is frozen").
- **"Why is X held back?":** solve again with X's newest version forced by a unit clause and
  report the resulting core.

## What the old Go code gets wrong

Found by reading the code, not by running these cases. These are behaviors not to carry over
and cases the new test suite should cover.

- **`Solutions.Less` (`solution.go:154`) is not a valid ordering.** When one solution has
  fewer names it falls through to comparing versions, and `Get(name)` returns nil for a name
  the other solution lacks, which `Version.Compare` dereferences. The chosen solution depends
  on the sort's comparison order.
- **"More packages first" installs unneeded packages:** dependencies of candidates that were
  never chosen.
- **Requests and dependencies rank differently.** For a requested package, repository priority
  beats version (`SelectRequest`); for a dependency, solution sorting looks only at version.
- **Two versions of one name can both be installed** when two packages require disjoint exact
  versions, because at-most-one constraints are only added per requirement.
- **`update` and `upgrade` jobs are ignored** (`solver.go:79`). The default policy revolves
  around these, so they must be implemented.
- **`InstalledPolicy.SelectSolution` returns nil.** Every caller uses `Updated`.
- **A frozen package satisfies requirements it does not meet.** `WhatProvides` (`pool.go:117`)
  returns a frozen candidate whether or not it satisfies the requirement, and `PruneProvides`
  then keeps only it. A package needing `x >= 2` can be installed against frozen `x@1`.
- **Installing a different version of a frozen package silently does nothing,** even though
  the comment in `pool.go` says it should fail.
- **Removing a frozen package removes its dependents and not the package itself.** The remove
  job negates both, while `generateSolutions` only emits removals for priority `-1`.
- **Installing A when it conflicts with installed B silently removes B,** without checking
  what depends on B.
- **`generateSolutions` looks each variable up again through `SelectRequest`,** which can
  return a different header than the variable represented (a frozen package of the same name
  sorts first).
- **`Cnf()` prints polarity inverted,** based on `printableLiteral` in the old library. Nothing
  calls `Cnf()`, `SatSolutions()`, or `Solutions()` outside the package.

## Still to decide (as of 2026-12-19)

- **Remove on a frozen package.** Suggested: raise an error before solving ("x is frozen;
  unfreeze first").
- **Install of a different version of a frozen package.** Suggested: let the solve fail so the
  explanation comes from the core.
- **Conflict with an installed package.** With the "stays installed" clause, the solve fails
  with an explanation instead of silently removing it. Decide whether to offer a way to
  consent to the removal.
- **What a remove job does to dependents:** remove them as before, or fail and list them.
- **The exact ordering of names** for install and upgrade, and whether Orbital records which
  packages were explicitly requested versus pulled in as dependencies.
- **Whether to set a decision limit,** and what to tell the user when it is hit.

## Risks

- **Core extraction cost.** Reducing a core runs one search per clause, making the failure
  path quadratic in clause count. Pairwise one-version-per-name clauses grow quadratically
  with the number of versions of a name. Unmeasured on a real pool; measure before relying on
  it, and consider encoding only packages reachable from the jobs and installed set.
- **Hard instances.** The search backtracks one decision at a time without conflict-driven
  clause learning. Package resolution problems are usually easy, so a decision limit acts as
  the safety net, and clause learning can be added to `osat` later without changing results.
- **The old Go `opm/solve` has no tests,** so there is no existing suite to port. The cases
  above need to be written from scratch and shared between Rust and Go as test vectors, just
  as `osat` does.
