#!/bin/sh
# setup.sh: install `ops`, the Orbital Package System, into a tree.
#
#   curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
#   sh setup.sh [--yes] [--name NAME] [--path PATH] [--repo REPOSITORY] [--channel CHANNEL]
#               [--treefile FILE] [--layer] [--no-register] [REQUEST]
#               [-- PROPERTY...]
#
# REQUEST is the package `ops` is installed from, as `ops install` takes one:
# `orbital`, which it is where none is given, or `orbital@1.2.3` for a version
# of it.
#
# What follows a -- is given to `ops apply` with your Treefile as it is: the
# options that are your Treefile's properties, as in `-- --channel beta`.
#
# The repository `ops` is installed from is platform.engineering/pel, by its
# short name: where it is is found by its publisher's records in DNS, which
# `ops` looks up and validates, then and each time the tree uses it. --repo
# and OPS_REPOSITORY say another, by its short name, publisher/name, or by
# its address, which is what has :// in it and is used as it is given.
#
# What it does:
#   1. Looks up the publisher's signature records for `ops` in DNS, over HTTPS,
#      from a resolver that validates DNSSEC, and accepts an answer only if the
#      resolver reports that it validated. A second resolver is tried if the
#      first gives no validated answer.
#   2. Picks the newest version published for this machine's platform, or the
#      version the request names.
#   3. Downloads that binary from the URL in the record.
#   4. Checks its SHA-512 against the record and stops if they differ.
#   5. Creates a tree (asking where) with `ops apply` and a Treefile. Without
#      one of your own, the Treefile is the publisher's repository, by its
#      short name unless an address was given, and the `ops` package of that
#      version; with --treefile or OPS_TREEFILE the tree
#      is made to match yours, and has `ops` in it only if yours lists it. The
#      downloaded binary is only used to do this. With --layer your Treefile
#      is laid over what the tree has instead: what it lists is added, and
#      nothing is removed, so it is run again and again on a tree that holds
#      other things. A tree that already exists is reused. One that Orbital 0.2 made is upgraded where it is, after
#      asking: it keeps its packages, and gets the Treefile's repositories.
#      `sudo` is used when the path is not writable, as with the default,
#      /opt/pel.
#   6. Makes it your current tree and prints the line to add to your PATH.
#
# It verifies a digest, not a signature: the digest comes from the publisher's
# DNS zone, which DNSSEC signs. `ops` verifies package signatures itself.
# This trusts the resolver that is queried and the TLS connection to it.
# Nothing is fetched but over https, and a redirect is followed only to https.
#
# Requires: sh, curl, awk, sed, sort, uname, mktemp, and shasum or sha512sum.

# Everything is inside one brace group, so the shell reads the whole script
# before running any of it: a download that is cut off runs nothing.
{
set -eu

AUTHORITY="${OPS_AUTHORITY:-platform.engineering}"
# The resolvers that are asked, in order: each answers in JSON and says
# whether it validated.
RESOLVERS="${OPS_SETUP_RESOLVERS:-https://cloudflare-dns.com/dns-query https://dns.google/resolve}"
# What `ops` is installed from, as `ops install` takes a request: a package,
# of the publisher above where it names none, and with @VERSION the version
# of it, which is then the version of ops that is downloaded too.
REQUEST="${OPS_REQUEST:-orbital}"
# The repository and channel it is installed from. The repository is said by
# its short name, publisher/name, which `ops` finds by its publisher's
# records in DNS, or by its address, which has :// in it.
REPOSITORY="${OPS_REPOSITORY:-platform.engineering/pel}"
CHANNEL="${OPS_CHANNEL:-stable}"
NAME="default"
TREE=""
GIVEN=""
# Whether a -- was given: what followed it is what is left of the arguments.
PASSED=""
# Whether the Treefile is laid over the tree's intent, and is not all of it.
LAYER=""
# A Treefile that says what the tree holds: a path, - for standard input, or
# in OPS_TREEFILE either a path or the Treefile's text.
TREEFILE="${OPS_TREEFILE:-}"
# Whether the tree is registered and made the user's current tree.
REGISTER=1
YES=""

# How things are said. To a person at a terminal they are laid out as `ops`
# lays them out: a mark and a color for what happened, and a spinner while
# something is fetched. To a pipe or a file they are plain lines, as they
# have always been. Color never says a thing alone, and NO_COLOR turns it off.
RICH=""
[ -t 2 ] && RICH=1
BOLD=""; DIM=""; RED=""; GREEN=""; YELLOW=""; CYAN=""; OFF=""
if [ -n "$RICH" ] && [ -z "${NO_COLOR:-}" ]; then
  ESC="$(printf '\033')"
  BOLD="$ESC[1m"; DIM="$ESC[2m"; RED="$ESC[1;31m"; GREEN="$ESC[32m"
  YELLOW="$ESC[33m"; CYAN="$ESC[36m"; OFF="$ESC[0m"
fi
# Marks that are not ASCII, unless the terminal's locale says it does not
# take them. One that says nothing is taken to.
M_OK="✓"; M_FAILED="✗"; M_NOTE="○"; FRAMES="⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏"
case "${LC_ALL:-${LC_CTYPE:-${LANG:-UTF-8}}}" in
  *[Uu][Tt][Ff]-8*|*[Uu][Tt][Ff]8*) ;;
  *) M_OK="ok"; M_FAILED="x"; M_NOTE="o"; FRAMES="| / - \\" ;;
esac

say() { printf '%s\n' "$*" >&2; }
# A step that finished: what it was, and what there is more to say of it.
ok() {
  if [ -n "$RICH" ]; then
    say "$GREEN$M_OK$OFF $1${2:+ $DIM$2$OFF}"
  else
    say "$1${2:+ $2}"
  fi
}
# Something that went wrong and stopped nothing, and something to know.
warn() {
  if [ -n "$RICH" ]; then say "$YELLOW! warning$OFF $*"; else say "warning: $*"; fi
}
note() {
  if [ -n "$RICH" ]; then say "$CYAN$M_NOTE note$OFF $*"; else say "$*"; fi
}
# What is being done, shown while it is done: a spinner at a terminal, which
# `settled` takes away, and nothing otherwise.
SPINNER=""
spin() {
  [ -n "$RICH" ] || return 0
  (
    while :; do
      for frame in $FRAMES; do
        printf '\r%s%s%s %s' "$CYAN" "$frame" "$OFF" "$1" >&2
        sleep 0.1 2>/dev/null || sleep 1
      done
    done
  ) &
  SPINNER=$!
}
settled() {
  [ -n "$SPINNER" ] || return 0
  kill "$SPINNER" 2>/dev/null || true
  wait "$SPINNER" 2>/dev/null || true
  SPINNER=""
  printf '\r\033[2K' >&2
}
# What went wrong, and on a line of its own what to do about it, where there
# is something.
die() {
  settled
  if [ -n "$RICH" ]; then
    say "$RED$M_FAILED error$OFF $1"
    [ -z "${2:-}" ] || say "    ${DIM}hint: $2$OFF"
  else
    say "error: $1"
    [ -z "${2:-}" ] || say "hint: $2"
  fi
  exit 1
}
# A question, asked at the terminal: what is asked, and what an empty answer
# is taken for. What is answered is in ANSWER.
ask() {
  if [ -n "$RICH" ]; then
    printf '%s?%s %s%s%s %s(%s)%s ' "$CYAN" "$OFF" "$BOLD" "$1" "$OFF" "$DIM" "$2" "$OFF" > /dev/tty
  else
    printf '%s [%s] ' "$1" "$2" > /dev/tty
  fi
  IFS= read -r ANSWER < /dev/tty || ANSWER=""
}
# Run ops with a registry of its own, which is deleted with the rest of the
# work directory, so that the user's is left untouched. What ops says along
# the way is passed on as it says it, a line at a time, without what it says
# of a PATH that is not the user's. What it answers goes where it went.
unregistered() {
  {
    {
      if env XDG_CONFIG_HOME="$WORK/config" "$@" 2>&1 1>&3 3>&-; then
        echo 0 > "$WORK/status"
      else
        echo 1 > "$WORK/status"
      fi
    } | while IFS= read -r line; do
      case "$line" in
        *PATH*) ;;
        # nor of a tree for another platform, which that registry has and
        # the user's has not
        *"was not made the current tree"*) ;;
        *) printf '%s\n' "$line" >&2 ;;
      esac
    done
  } 3>&1
  [ "$(cat "$WORK/status")" -eq 0 ]
}
usage() {
  cat <<'USAGE'
Install ops, the Orbital Package System, into a tree.

Usage: sh setup.sh [OPTIONS] [REQUEST] [-- PROPERTY...]
       curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- [OPTIONS] [REQUEST] [-- PROPERTY...]

Arguments:
  [REQUEST]          The package ops is installed from, and with @VERSION the
                     version of it, as in orbital@1.2.3 [default: orbital, at
                     the newest version published]
  [-- PROPERTY...]   Options for your Treefile's properties, given to
                     `ops apply` as they are: -- --channel beta. Needs a
                     Treefile. The tree remembers what they were given

Options:
  -y, --yes          Do not prompt; use the default tree path
      --name NAME    Name to register the tree under [default: default]
      --path PATH    Directory to create the tree in [default: /opt/pel]
      --repo REPOSITORY
                     Repository to install ops from: its short name,
                     publisher/name, which is looked up in the publisher's
                     DNS records, or its address, a URI ending in
                     publisher/name [default: platform.engineering/pel]
      --channel NAME Channel to install from [default: stable]
      --treefile FILE
                     Make the tree match this Treefile instead of installing
                     ops: its repositories and exactly its packages. Use - to
                     read it from standard input (not with `curl | sh`)
      --layer        Lay the Treefile over what the tree has: add what it
                     lists and remove nothing. Safe to run again, and on a
                     tree that holds other things. Needs a Treefile
      --no-register  Do not register the tree or make it your current tree,
                     as on a build machine
  -h, --help         Print this help

Without --treefile, a new tree gets the publisher's repository, by its short
name unless --repo gives an address, and the ops package. An existing tree keeps what it has, and ops is installed or updated.

Environment:
  OPS_TREEFILE         A Treefile: a path, or the Treefile's text
  OPS_REQUEST          The request, where none is given as an argument
  OPS_AUTHORITY, OPS_REPOSITORY, OPS_CHANNEL, OPS_SETUP_RESOLVERS
                       Override the publisher, repository, channel and
                       DNS-over-HTTPS resolvers
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    -y|--yes) YES=1 ;;
    --name) [ $# -ge 2 ] || die "--name requires a value"; NAME="$2"; shift ;;
    --path) [ $# -ge 2 ] || die "--path requires a value"; TREE="$2"; shift ;;
    --repo) [ $# -ge 2 ] || die "--repo requires a value"; REPOSITORY="$2"; shift ;;
    --channel) [ $# -ge 2 ] || die "--channel requires a value"; CHANNEL="$2"; shift ;;
    --treefile) [ $# -ge 2 ] || die "--treefile requires a value"; TREEFILE="$2"; shift ;;
    --layer) LAYER="--layer" ;;
    --no-register) REGISTER="" ;;
    -h|--help) usage; exit 0 ;;
    # what follows is for `ops apply`, and is left as it is: the options
    # that are the Treefile's properties, which are not known here
    --) shift; PASSED=1; break ;;
    -*) die "unknown option $1" "see --help for the options, and give a Treefile's properties after a --" ;;
    *)
      [ -z "$GIVEN" ] || die "more than one request was given: $GIVEN and $1" "see --help"
      GIVEN="$1"; REQUEST="$1" ;;
  esac
  shift
done

[ -z "$PASSED" ] || [ $# -eq 0 ] || [ -n "$TREEFILE" ] ||
  die "what follows the -- is for a Treefile's properties, and no Treefile was given" "give one with --treefile FILE, or in OPS_TREEFILE"
[ -z "$LAYER" ] || [ -n "$TREEFILE" ] ||
  die "--layer needs a Treefile to lay over the tree" "give one with --treefile FILE, or in OPS_TREEFILE"

# The repository is given by where it is, where what was given has :// in
# it, and otherwise by its short name: which of the two the Treefile says.
case "$REPOSITORY" in
  *://*) REPOSITORY_BY="address" ;;
  *) REPOSITORY_BY="name" ;;
esac

# The request: a package, with its publisher or without, and after an @ the
# version of it. The version of ops that is downloaded is the release it
# names, major.minor.patch, whatever build of it is asked for after a _.
PACKAGE="${REQUEST%%@*}"
ASKED_VERSION=""
case "$REQUEST" in
  *@*) ASKED_VERSION="${REQUEST#*@}"
       [ -n "$ASKED_VERSION" ] || die "the request $REQUEST names no version after the @" ;;
esac
[ -n "$PACKAGE" ] || die "the request $REQUEST names no package"
case "$PACKAGE" in
  *[!A-Za-z0-9._/-]*|/*|*/|*/*/*) die "the request $REQUEST does not name a package" "as in orbital, or orbital@1.2.3" ;;
  */*) ;;
  *) PACKAGE="$AUTHORITY/$PACKAGE" ;;
esac
WANT_VERSION="${ASKED_VERSION%%_*}"
if [ -n "$WANT_VERSION" ]; then
  printf '%s' "$WANT_VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' ||
    die "the request $REQUEST does not name a version" "a version is major.minor.patch, as in orbital@1.2.3"
fi

for tool in curl awk sed sort uname mktemp; do
  command -v "$tool" >/dev/null 2>&1 || die "$tool is required but was not found"
done
if command -v sha512sum >/dev/null 2>&1; then
  digest_of() { sha512sum "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
  digest_of() { shasum -a 512 "$1" | awk '{print $1}'; }
else
  die "shasum or sha512sum is required but neither was found"
fi

case "$(uname -s)" in
  Linux) OS=linux ;;
  Darwin) OS=darwin ;;
  *) die "unsupported operating system: $(uname -s)" ;;
esac
case "$(uname -m)" in
  x86_64|amd64) ARCH=x8664 ;;
  arm64|aarch64) ARCH=arm64 ;;
  *) die "unsupported architecture: $(uname -m)" ;;
esac

WORK="$(mktemp -d)"
trap 'settled; rm -rf "$WORK"' EXIT INT TERM

# Everything is fetched over https, with TLS 1.2 or later, and a redirect is
# followed only to https: nothing is asked for or taken in the clear. A file
# is read only where that was asked for, which is for testing.
PROTOCOLS="=https"
[ -z "${OPS_SETUP_ALLOW_FILE:-}" ] || PROTOCOLS="=https,file"
fetch() { curl --proto "$PROTOCOLS" --proto-redir "=https" --tlsv1.2 "$@"; }
# A resolver says whether it validated an answer, and that is worth what the
# connection to it is: so one that is not asked over https is not asked.
for resolver in $RESOLVERS; do
  case "$resolver" in
    https://*) ;;
    file://*) [ -n "${OPS_SETUP_ALLOW_FILE:-}" ] || die "refusing to ask the resolver $resolver: only https is allowed" ;;
    *) die "refusing to ask the resolver $resolver: only https is allowed" ;;
  esac
done

# The TXT records of a name, one to a line, from one resolver: nothing, and a
# failure, unless the resolver answered and says it validated the answer.
records_from() {
  resolver="$1"
  answer="$WORK/answer.json"
  fetch -fsS --max-time 20 -H 'accept: application/dns-json' \
    "$resolver?name=ops._sig._opki.$AUTHORITY&type=TXT&do=1" -o "$answer" 2>/dev/null || return 1
  # one line, without the spaces JSON may have around its punctuation
  flat="$(tr -d '\n\r' < "$answer")"
  printf '%s' "$flat" | grep -Eq '"Status"[[:space:]]*:[[:space:]]*0[,}]' || return 1
  printf '%s' "$flat" | grep -Eq '"AD"[[:space:]]*:[[:space:]]*true' || return 1
  # each "data" is a TXT record, as quoted strings with a space between
  printf '%s' "$flat" | awk '
    {
      text = $0
      while (match(text, /"data"[ \t]*:[ \t]*"/)) {
        text = substr(text, RSTART + RLENGTH)
        value = ""
        while (length(text) > 0) {
          c = substr(text, 1, 1)
          if (c == "\\") { value = value substr(text, 2, 1); text = substr(text, 3); continue }
          if (c == "\"") { text = substr(text, 2); break }
          value = value c
          text = substr(text, 2)
        }
        # the strings of one record are one string
        gsub(/" "/, "", value)
        gsub(/^"|"$/, "", value)
        print value
      }
    }'
}

RECORDS=""
spin "Looking up ops releases"
for resolver in $RESOLVERS; do
  if RECORDS="$(records_from "$resolver")" && [ -n "$RECORDS" ]; then
    settled
    # to a person this is said once the release is chosen, below
    [ -n "$RICH" ] || say "Looked up ops releases via $resolver (DNSSEC validated)"
    break
  fi
  settled
  warn "$resolver did not return a DNSSEC-validated answer"
  RECORDS=""
  spin "Looking up ops releases"
done
settled
[ -n "$RECORDS" ] || die "could not get a DNSSEC-validated answer for ops._sig._opki.$AUTHORITY from any resolver"

# The value of a tag of a record.
tag() { printf '%s' "$1" | tr ';' '\n' | sed -n "s/^[[:space:]]*$2=//p" | head -n 1; }

# The record for this machine with the highest version: major.minor.patch,
# compared as three numbers.
CHOSEN="$(
  printf '%s\n' "$RECORDS" | while IFS= read -r record; do
    [ "$(tag "$record" v)" = "opki1" ] || continue
    [ "$(tag "$record" k)" = "sig" ] || continue
    [ "$(tag "$record" os)" = "$OS" ] || continue
    [ "$(tag "$record" arch)" = "$ARCH" ] || continue
    version="$(tag "$record" ver)"
    printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || continue
    [ -z "$WANT_VERSION" ] || [ "$version" = "$WANT_VERSION" ] || continue
    printf '%s %s\n' "$version" "$record"
  done | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1
)"
if [ -z "$CHOSEN" ]; then
  [ -z "$WANT_VERSION" ] || die "$AUTHORITY has not published ops $WANT_VERSION for $OS-$ARCH"
  die "$AUTHORITY has not published ops for $OS-$ARCH"
fi
VERSION="${CHOSEN%% *}"
# what is installed: the request as it was given, where it names a version,
# and otherwise the package at the version of ops that was downloaded
INSTALL="$PACKAGE@${ASKED_VERSION:-$VERSION}"
RECORD="${CHOSEN#* }"
URI="$(tag "$RECORD" u)"
WANTED="$(tag "$RECORD" d)"

case "$WANTED" in
  sha512:*) WANTED="${WANTED#sha512:}" ;;
  *) die "the record for ops $VERSION has no SHA-512 digest" ;;
esac
case "$URI" in
  https://*) ;;
  file://*) [ -n "${OPS_SETUP_ALLOW_FILE:-}" ] || die "refusing to download ops $VERSION from $URI: only https is allowed" ;;
  *) die "refusing to download ops $VERSION from $URI: only https is allowed" ;;
esac

if [ -n "$RICH" ]; then
  ok "Found ${BOLD}ops $VERSION$OFF for $OS-$ARCH" "(DNSSEC validated)"
  spin "Downloading ${BOLD}ops $VERSION$OFF"
else
  say "Downloading ops $VERSION for $OS-$ARCH from $URI"
fi
fetch -fsSL --max-time 600 "$URI" -o "$WORK/ops" || die "failed to download $URI"
settled
HAVE="$(digest_of "$WORK/ops")"
[ "$HAVE" = "$WANTED" ] || die "checksum mismatch for ops $VERSION: expected SHA-512 $WANTED, got $HAVE"
chmod 755 "$WORK/ops"
if [ -n "$RICH" ]; then
  ok "Downloaded and verified ${BOLD}ops $VERSION$OFF" "(SHA-512 matches the published record)"
else
  say "Verified ops $VERSION (SHA-512 matches the published record)"
fi

# Where the tree is made: what was said, or what is answered. Run as
# `curl … | sh`, there is no terminal on the input, so the terminal is asked.
DEFAULT="/opt/pel"
if [ -z "$TREE" ]; then
  if [ -n "$YES" ]; then
    TREE="$DEFAULT"
  elif (: > /dev/tty) 2>/dev/null && (: < /dev/tty) 2>/dev/null; then
    ask "Where should the tree be created?" "$DEFAULT"
    TREE="$ANSWER"
    [ -n "$TREE" ] || TREE="$DEFAULT"
  else
    die "cannot prompt for the tree path without a terminal" "pass --path PATH, or --yes to use $DEFAULT"
  fi
fi

# Use sudo for the tree if its location is not writable by this user. Only
# the tree is created as root: the registry of trees stays the user's.
AS=""
above="$TREE"
while [ ! -e "$above" ]; do above="$(dirname "$above")"; done
if [ ! -w "$above" ] && [ "$(id -u)" -ne 0 ]; then
  command -v sudo >/dev/null 2>&1 || die "$above is not writable and sudo was not found" "choose another location with --path"
  note "$above is not writable by $(id -un): using sudo to set up the tree"
  AS="sudo"
fi

# What the tree is to hold. A Treefile that was given says all of it. Without
# one, a new tree gets the publisher's repository and the ops package.
SUPPLIED=""
if [ -n "$TREEFILE" ]; then
  SUPPLIED=1
  if [ "$TREEFILE" = "-" ]; then
    cat > "$WORK/Treefile"
  elif [ -f "$TREEFILE" ]; then
    cp "$TREEFILE" "$WORK/Treefile"
  else
    # not a file: the Treefile itself, as OPS_TREEFILE may hold it
    printf '%s\n' "$TREEFILE" > "$WORK/Treefile"
  fi
else
  cat > "$WORK/Treefile" <<TREEFILE
amends "orbital:/treefile.pkl"

repositories {
  new {
    $REPOSITORY_BY = "$REPOSITORY"
    channels { "$CHANNEL" }
  }
}

packages {
  "$INSTALL"
}
TREEFILE
fi

# A tree that is already there must be one this ops can read, or one that
# Orbital 0.2 made, which is upgraded where it is. A tree of Orbital 0.2 keeps
# its state in a bbolt file, which is known by the four bytes after the
# header of its first page.
EXISTS=""
UPGRADED=""
if [ -e "$TREE/.ops" ]; then
  # looked for first: the configuration of a tree of Orbital 0.2 may be one
  # this ops reads, though it cannot read the tree
  if [ "$(od -An -tx1 -j16 -N4 "$TREE/.ops/state.db" 2>/dev/null | tr -d ' \n')" = "edda0ced" ]; then
    note "$TREE holds a tree made by Orbital 0.2. It can be upgraded in place:"
    say "    - every installed package is kept, and updated where a newer one is published"
    say "    - its repositories are replaced by the new ones"
    say "    - what Orbital 0.2 kept is left in $TREE/.ops-v2"
    if [ -z "$YES" ]; then
      if (: > /dev/tty) 2>/dev/null && (: < /dev/tty) 2>/dev/null; then
        ask "Upgrade the tree at $TREE?" "y/N"
        case "$ANSWER" in
          y|Y|yes|Yes|YES) ;;
          *) die "cancelled: the tree at $TREE was not changed" ;;
        esac
      else
        die "cannot ask whether to upgrade the tree at $TREE without a terminal" "pass --yes to upgrade it, or --path PATH to use another location"
      fi
    fi
    # `ops tree upgrade` fetches what it needs before it changes the tree,
    # then updates its packages and installs what the Treefile lists.
    if [ -n "$REGISTER" ]; then
      $AS "$WORK/ops" --tree "$TREE" --yes tree upgrade "$WORK/Treefile" --name "$NAME" "$@"
    else
      unregistered $AS "$WORK/ops" --tree "$TREE" --yes tree upgrade "$WORK/Treefile" "$@" || exit 1
    fi
    EXISTS=1
    UPGRADED=1
  # asked as the ops that was downloaded asks it: one from before 0.14 has
  # no `cfg`, and a newer one no `tree config`
  elif "$WORK/ops" --tree "$TREE" cfg show tree >/dev/null 2>&1 ||
    "$WORK/ops" --tree "$TREE" tree config >/dev/null 2>&1; then
    EXISTS=1
  else
    die "$TREE holds a tree this version of ops cannot read" "choose another location with --path, or move that tree away first"
  fi
fi

if [ -n "$UPGRADED" ]; then
  : # the upgrade updated the tree and installed what the Treefile lists
elif [ -n "$SUPPLIED" ] || [ -z "$EXISTS" ]; then
  # `ops apply` creates the tree if needed, sets its repositories, and installs
  # and removes packages until the tree matches the Treefile exactly. With
  # --layer it adds the Treefile's repositories and packages to what the
  # tree has, and removes nothing.
  if [ -n "$EXISTS" ]; then
    case "$LAYER" in
      "") note "Applying the Treefile to the existing tree at $TREE" ;;
      *) note "Laying the Treefile over the existing tree at $TREE" ;;
    esac
  fi
  if [ -n "$REGISTER" ]; then
    $AS "$WORK/ops" --tree "$TREE" --yes apply $LAYER "$WORK/Treefile" --name "$NAME" "$@"
  else
    # `ops apply` registers a tree it creates: here it is given a registry of
    # its own.
    unregistered $AS "$WORK/ops" --tree "$TREE" --yes apply $LAYER "$WORK/Treefile" "$@" || exit 1
  fi
else
  # An existing tree and no Treefile: the tree may hold other packages by now,
  # so nothing is removed. ops is installed or brought up to this version.
  note "Using the existing tree at $TREE"
  $AS "$WORK/ops" --tree "$TREE" refresh
  $AS "$WORK/ops" --tree "$TREE" --yes install "$INSTALL"
fi
if [ -z "$SUPPLIED" ]; then
  [ -x "$TREE/bin/ops" ] || die "installing $INSTALL did not create $TREE/bin/ops"
fi

# Make the tree the user's current one, with the ops that is now in it. This
# is a convenience: if it fails, ops is still installed, so it only warns.
CURRENT=""
if [ -n "$REGISTER" ] && [ "$(id -u)" -ne 0 ]; then
  # the ops in the tree, or the downloaded one for a tree that has none
  ops="$TREE/bin/ops"
  [ -x "$ops" ] || ops="$WORK/ops"
  # Already the current tree, as one that `ops apply` just made is where
  # there was none? Then there is nothing to switch, and nothing is said of
  # the PATH a second time.
  current="${XDG_CONFIG_HOME:-$HOME/.config}/orbital/current"
  : > "$WORK/switch.err"
  if [ "$(cd "$current" 2>/dev/null && pwd -P)" = "$(cd "$TREE" && pwd -P)" ]; then
    CURRENT=1
  # already registered (or adopted on this first use of the registry)?
  elif "$ops" tree switch "$TREE" >/dev/null 2>"$WORK/switch.err"; then
    CURRENT=1
  else
    # register it, under the first name that is free
    for name in "$NAME" "$NAME-2" "$NAME-3" "$NAME-4" "$NAME-5"; do
      if "$ops" tree add "$name" "$TREE" >/dev/null 2>&1; then
        "$ops" tree switch "$name" >/dev/null 2>"$WORK/switch.err" && CURRENT=1
        break
      fi
    done
  fi
  # What `ops tree switch` says of the PATH is not passed on: it is said
  # once, at the end, whichever way the tree came to be the current one.
fi

say ""
if [ -n "$SUPPLIED" ]; then
  ok "Applied the Treefile to $BOLD$TREE$OFF"
else
  ok "Installed ${BOLD}ops $VERSION$OFF in $BOLD$TREE$OFF"
fi
# under it, and in from it where a person reads
IN=""
[ -z "$RICH" ] || IN="  "
if [ -n "$CURRENT" ]; then
  say "$IN${DIM}It is now your current tree.$OFF"
  # As `ops tree switch` says it: the current tree's programs are reached
  # through one place, whichever tree is the current one, and that place is
  # what goes on the PATH. Nothing is said where it is there already.
  bin="${XDG_CONFIG_HOME:-$HOME/.config}/orbital/current/bin"
  case ":$PATH:" in
    *":$bin:"*) ;;
    *)
      if [ -n "$RICH" ]; then
        say "$CYAN$M_NOTE note$OFF the current tree's bin directory is not on your PATH. Add this line to your shell profile:"
      else
        say "note: the current tree's bin directory is not on your PATH. Add this line to your shell profile:"
      fi
      say "  export PATH=\"$bin:\$PATH\""
      ;;
  esac
elif [ -z "$REGISTER" ] || [ "$(id -u)" -eq 0 ]; then
  say "$IN${DIM}Its programs are in $TREE/bin.$OFF"
else
  warn "could not make $TREE your current tree. Its programs are in $TREE/bin."
fi

exit 0
}
