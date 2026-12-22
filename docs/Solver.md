# Dependency resolution with osat

Notes for building the solve layer on [osat](https://github.com/platform-engineering-labs/osat), and
[osat-go](https://github.com/platform-engineering-labs/osat-go) for the Go port. They were written
on 2026-12-19 from a reading of the Go implementation this rewrite replaces
([orbital](https://github.com/platform-engineering-labs/orbital), `opm/solve` and `ops/pool.go`),
which uses `github.com/zps-io/sat`. File names and line numbers below refer to that repository at
commit `27f9766` on its `orbital-v2` branch.

**They are history now.** The solve layer was built on 2026-12-22, and its rules are in
`Design.md`, under Solving, which is what holds where the two differ. What was still to decide
is decided, and recorded in `Plan.md` under layer 4.

## Why

The old solver enumerates every satisfying assignment and the Go orbital then sorts them to pick one. Every
variable the clauses leave free doubles the number of solutions, so the work is exponential in the
number of optional packages. osat returns one solution, the best under an order the caller supplies,
and a Rust and a Go implementation return the same one.

## What osat does

- The caller gives it variables, clauses and an ordered list of preferred literals.
- It returns the single best model in that order: the first preference is met if any solution meets
  it, then the second given the first, and so on. A variable with no preference is false unless
  something needs it.
- When there is no solution it returns a core: indexes of clauses that cannot hold together, with no
  clause that could be left out.
- `solve_with` takes a limit on decisions and returns `Limit` if the search runs out
  (`SolveWith(osat.MaxDecisions(n))` in Go).
- It knows nothing about packages. Orbital keeps the map from package id to variable and from clause
  index to the job, dependency or conflict the clause came from.

The exact rules are in osat's crate documentation, at the top of its `src/lib.rs`.

## Decisions already made

- **Lexicographic preference, not count-based.** When not every package can be newest, the
  highest-ranked name gets its newest possible version, then the next. The alternative, most packages
  at their newest, was considered and left for a possible second policy later.
- **The default policy keeps packages as up to date as possible.** An installed version gets no
  special rank; it is ranked by version like any other candidate. "Prefer what is installed" is the
  alternative policy: same clauses, different order.
- **Frozen is a hard constraint, not a preference.**

## The encoding to build

One variable per package id (`name@version`), as now.

Clauses:

- **Install job:** one clause listing every candidate that satisfies the request. Do not pre-pick one
  with `SelectRequest`; "newest possible" needs the solver to fall back to the next version when the
  newest cannot be installed. This is a behaviour change: today that case fails.
- **Dependency:** `¬pkg ∨ candidate ∨ candidate ...` over the candidates that really satisfy the
  requirement.
- **Conflict:** `¬pkg ∨ ¬candidate` for each candidate.
- **One version per name:** pairwise `¬a ∨ ¬b` over all versions of a name. Today this is only done
  per requirement (`solver.go:112`), see the bugs below.
- **Frozen package:** a unit clause, "this exact version is installed".
- **Installed package stays installed:** for each installed name not targeted by a remove job, a
  clause saying some version of it is present. Without it, an installed package nothing depends on
  would be dropped, because unlisted and "avoid" preferences pull towards not installed.
- **Remove job:** `¬pkg`, plus whatever is decided for its dependents (today they are removed too,
  `addRmClauses`).
- **Installed packages' own dependencies** need to be clauses as well, or a solution can break
  something already installed.

Preference order:

- Rank the names: requested packages first, then the rest in dependency order from them. For upgrade,
  packages nothing else depends on come first.
- Within a name, list the candidates worst first, each preferring false (`negative()`). The best
  candidate is then true only when something requires it, and nothing unneeded is installed.
- Which candidate is "best" is the policy: newest version for the default, installed version first
  for the alternative.

Reading the answer back:

- Model: true and not installed is an install, true and installed is a no-op, false and installed is
  a remove. The Go `Solution` type and its `Graph()` ordering of operations are unaffected by the
  solver change and are a fair model for the Rust side.
- Core: map the clause indexes back to their sources to say why, for example "A needs x >= 2, but
  x@1 is frozen".
- "Why is X held back?": solve again with X's newest version forced by a unit clause and report the
  core.

## What the Go code gets wrong

Found by reading the code, not by running these cases. These are behaviours not to carry over, and
cases the new tests should cover.

- **`Solutions.Less` (`solution.go:154`) is not a valid ordering.** When one solution has fewer names
  it falls through to comparing versions, and `Get(name)` returns nil for a name the other solution
  lacks, which `Version.Compare` dereferences. The chosen solution depends on the sort's comparison
  sequence.
- **"More packages first" installs things nothing needs:** dependencies of candidates that were not
  chosen.
- **Requests and dependencies rank differently.** For a requested package repo priority beats
  version (`SelectRequest`); for a dependency the solution sort looks at version only.
- **Two versions of one name can both be installed** when two packages require it at disjoint exact
  versions, because at-most-one is per requirement.
- **`update` and `upgrade` jobs are ignored** (`solver.go:79`). The default policy is mostly about
  these, so they have to be implemented.
- **`InstalledPolicy.SelectSolution` returns nil.** Every caller uses `Updated`.
- **A frozen package satisfies requirements it does not meet.** `WhatProvides` (`pool.go:117`)
  returns a frozen candidate whether or not it satisfies the requirement, and `PruneProvides` then
  keeps only it. A package needing `x >= 2` is installed against frozen `x@1`.
- **Installing a different version of a frozen package silently does nothing,** where the comment in
  `pool.go` says it should fail.
- **Removing a frozen package removes its dependents and not the package.** The remove job negates
  both; `generateSolutions` only emits removals for priority -1.
- **Installing A that conflicts with installed B silently removes B,** without looking at what
  depends on B.
- **`generateSolutions` looks each variable up again through `SelectRequest`,** which can return a
  different header than the variable stood for (a frozen package of the same name sorts first).
- **`Cnf()` prints polarity inverted,** as far as I can tell from `printableLiteral` in the old
  library. Nothing calls it, or `SatSolutions()` or `Solutions()`, outside the package.

## Still to decide

- **Remove on a frozen package.** Suggested: an error raised before solving ("x is frozen; unfreeze
  first").
- **Install of a different version of a frozen package.** Suggested: let the solve fail so the
  message comes from the core.
- **Conflict with an installed package.** With the "stays installed" clause the solve fails with an
  explanation instead of removing it. Decide whether there should be a way to consent to the removal.
- **What a remove job does to dependents:** remove them as now, or fail and list them.
- **The exact order of names** for install and for upgrade, and whether orbital records which
  packages the user asked for as opposed to ones pulled in as dependencies.
- **Whether to set a decision limit,** and what to tell the user when it is hit.

## Risks

- **Core cost.** Reducing a core runs one search per clause, so the failure path is quadratic in the
  number of clauses. Pairwise one-version-per-name clauses grow with the square of the versions of a
  name. Unmeasured on a real pool; measure before relying on it, and consider only encoding the
  packages reachable from the jobs and the installed set.
- **Hard instances.** The search backtracks one decision at a time and does not learn from
  conflicts. Package problems are usually easy, but a limit is the safety net. Learning can be added
  to osat later without changing results.
- **The Go `opm/solve` has no tests,** so there is no existing suite to port. The cases above need
  writing from scratch, and the Rust and Go sides should share them as vectors, as osat does.
