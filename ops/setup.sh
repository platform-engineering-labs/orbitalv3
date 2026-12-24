#!/bin/sh
# setup.sh: install `ops`, the Orbital Package System, into a tree.
#
#   curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
#   sh setup.sh [--yes] [--name NAME] [--path PATH] [--repo ADDRESS] [--channel CHANNEL]
#
# What it does:
#   1. Looks up the publisher's signature records for `ops` in DNS, over HTTPS,
#      from a resolver that validates DNSSEC, and accepts an answer only if the
#      resolver reports that it validated. A second resolver is tried if the
#      first gives no validated answer.
#   2. Picks the newest version published for this machine's platform.
#   3. Downloads that binary from the URL in the record.
#   4. Checks its SHA-512 against the record and stops if they differ.
#   5. Creates a tree (asking where), adds the publisher's repository to it,
#      and installs the `ops` package of that version into the tree. The
#      downloaded binary is only used to do this. A tree that already exists at
#      the path is reused. `sudo` is used when the path is not writable, as
#      with the default, /opt/pel.
#   6. Makes it your current tree and prints the line to add to your PATH.
#
# It verifies a digest, not a signature: the digest comes from the publisher's
# DNS zone, which DNSSEC signs. `ops` verifies package signatures itself.
# This trusts the resolver that is queried and the TLS connection to it.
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
# The package `ops` is, and the repository and channel it is installed from.
PACKAGE="${OPS_PACKAGE:-$AUTHORITY/orbital}"
REPOSITORY="${OPS_REPOSITORY:-https://hub.platform.engineering/ops/platform.engineering/pel}"
CHANNEL="${OPS_CHANNEL:-stable}"
NAME="default"
TREE=""
YES=""

say() { printf '%s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }
usage() {
  cat <<'USAGE'
Install ops, the Orbital Package System, into a tree.

Usage: sh setup.sh [OPTIONS]
       curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh -s -- [OPTIONS]

Options:
  -y, --yes          Do not prompt; use the default tree path
      --name NAME    Name to register the tree under [default: default]
      --path PATH    Directory to create the tree in [default: /opt/pel]
      --repo ADDRESS Repository to install ops from
      --channel NAME Channel to install from [default: stable]
  -h, --help         Print this help

Environment: OPS_AUTHORITY, OPS_PACKAGE, OPS_REPOSITORY, OPS_CHANNEL,
OPS_SETUP_RESOLVERS override the publisher, package, repository, channel and
DNS-over-HTTPS resolvers.
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    -y|--yes) YES=1 ;;
    --name) [ $# -ge 2 ] || die "--name requires a value"; NAME="$2"; shift ;;
    --path) [ $# -ge 2 ] || die "--path requires a value"; TREE="$2"; shift ;;
    --repo) [ $# -ge 2 ] || die "--repo requires a value"; REPOSITORY="$2"; shift ;;
    --channel) [ $# -ge 2 ] || die "--channel requires a value"; CHANNEL="$2"; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
  shift
done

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
trap 'rm -rf "$WORK"' EXIT INT TERM

# The TXT records of a name, one to a line, from one resolver: nothing, and a
# failure, unless the resolver answered and says it validated the answer.
records_from() {
  resolver="$1"
  answer="$WORK/answer.json"
  curl -fsS --max-time 20 -H 'accept: application/dns-json' \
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
for resolver in $RESOLVERS; do
  if RECORDS="$(records_from "$resolver")" && [ -n "$RECORDS" ]; then
    say "Looked up ops releases via $resolver (DNSSEC validated)"
    break
  fi
  say "warning: $resolver did not return a DNSSEC-validated answer"
  RECORDS=""
done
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
    printf '%s %s\n' "$version" "$record"
  done | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1
)"
[ -n "$CHOSEN" ] || die "$AUTHORITY has not published ops for $OS-$ARCH"
VERSION="${CHOSEN%% *}"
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

say "Downloading ops $VERSION for $OS-$ARCH from $URI"
curl -fsSL --max-time 600 "$URI" -o "$WORK/ops" || die "failed to download $URI"
HAVE="$(digest_of "$WORK/ops")"
[ "$HAVE" = "$WANTED" ] || die "checksum mismatch for ops $VERSION: expected SHA-512 $WANTED, got $HAVE"
chmod 755 "$WORK/ops"
say "Verified ops $VERSION (SHA-512 matches the published record)"

# Where the tree is made: what was said, or what is answered. Run as
# `curl … | sh`, there is no terminal on the input, so the terminal is asked.
DEFAULT="/opt/pel"
if [ -z "$TREE" ]; then
  if [ -n "$YES" ]; then
    TREE="$DEFAULT"
  elif (: > /dev/tty) 2>/dev/null && (: < /dev/tty) 2>/dev/null; then
    printf 'Where should the tree be created? [%s] ' "$DEFAULT" > /dev/tty
    IFS= read -r TREE < /dev/tty || TREE=""
    [ -n "$TREE" ] || TREE="$DEFAULT"
  else
    die "cannot prompt for the tree path without a terminal: pass --path PATH, or --yes to use $DEFAULT"
  fi
fi

# Use sudo for the tree if its location is not writable by this user. Only
# the tree is created as root: the registry of trees stays the user's.
AS=""
above="$TREE"
while [ ! -e "$above" ]; do above="$(dirname "$above")"; done
if [ ! -w "$above" ] && [ "$(id -u)" -ne 0 ]; then
  command -v sudo >/dev/null 2>&1 || die "$above is not writable and sudo was not found: choose another location with --path"
  say "$above is not writable by $(id -un): using sudo to set up the tree"
  AS="sudo"
fi

# A tree that is already there is reused if this ops can read it. One it
# cannot read is most likely from an older Orbital, and is left alone.
if [ -e "$TREE/.ops" ]; then
  if "$WORK/ops" --tree "$TREE" tree config >/dev/null 2>&1; then
    say "Using the existing tree at $TREE"
  else
    die "$TREE holds a tree this version of ops cannot read (it may be from an older Orbital). Choose another location with --path, or move that tree away first"
  fi
else
  # a name that is already registered to another tree cannot be used again
  if [ -z "$AS" ] && [ "$(id -u)" -ne 0 ]; then
    for name in "$NAME" "$NAME-2" "$NAME-3" "$NAME-4" "$NAME-5"; do
      "$WORK/ops" --json tree list 2>/dev/null | grep -Fq "\"name\":\"$name\"" || { NAME="$name"; break; }
    done
  fi
  # tree init prints the PATH line itself when it registers the tree
  $AS "$WORK/ops" tree init "$NAME" "$TREE" 2>"$WORK/init.err" || { cat "$WORK/init.err" >&2; exit 1; }
  grep -v 'PATH' "$WORK/init.err" >&2 || true
fi

# Add the repository unless the tree already has it, then install ops into
# the tree as a package, so it is updated like any other package.
REPO_NAME="$(printf '%s' "$REPOSITORY" | awk -F/ '{ print $(NF-1) "/" $NF }')"
if "$WORK/ops" --tree "$TREE" --json repo list 2>/dev/null | grep -Fq "\"repository\":\"$REPO_NAME\""; then
  say "Repository $REPO_NAME is already in the tree"
else
  $AS "$WORK/ops" --tree "$TREE" repo add "$REPOSITORY" --channel "$CHANNEL"
fi
$AS "$WORK/ops" --tree "$TREE" refresh
$AS "$WORK/ops" --tree "$TREE" --yes install "$PACKAGE@$VERSION"
[ -x "$TREE/bin/ops" ] || die "installing $PACKAGE@$VERSION did not create $TREE/bin/ops"

# Make the tree the user's current one, with the ops that is now in it. This
# is a convenience: if it fails, ops is still installed, so it only warns.
CURRENT=""
if [ "$(id -u)" -ne 0 ]; then
  ops="$TREE/bin/ops"
  # already registered (or adopted on this first use of the registry)?
  if "$ops" tree switch "$TREE" 2>"$WORK/switch.err"; then
    CURRENT=1
  else
    # register it, under the first name that is free
    for name in "$NAME" "$NAME-2" "$NAME-3" "$NAME-4" "$NAME-5"; do
      if "$ops" tree add "$name" "$TREE" >/dev/null 2>&1; then
        "$ops" tree switch "$name" 2>"$WORK/switch.err" && CURRENT=1
        break
      fi
    done
  fi
  # ops prints the PATH line here when it is needed
  [ -z "$CURRENT" ] || grep -v '^Switched' "$WORK/switch.err" >&2 || true
fi

say ""
say "Installed ops $VERSION in $TREE"
if [ -n "$CURRENT" ]; then
  say "$TREE is now your current tree. Run \`ops --help\` to get started."
elif [ "$(id -u)" -eq 0 ]; then
  say "Run $TREE/bin/ops, or as your own user run \`$TREE/bin/ops tree switch $TREE\` to make it your current tree."
else
  say "warning: could not make $TREE your current tree. Run \`$TREE/bin/ops tree add NAME $TREE\` and then \`$TREE/bin/ops tree switch NAME\`."
fi

exit 0
}
