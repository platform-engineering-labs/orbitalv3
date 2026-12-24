#!/bin/sh
# setup.sh: get `ops`, and make a tree with it.
#
#   curl -fsSL https://hub.platform.engineering/get/orbital.sh | sh
#   sh setup.sh [--yes] [--name NAME] [--path PATH] [--repo ADDRESS] [--channel CHANNEL]
#
# What it does:
#   1. Reads the publisher's signature records for `ops` from DNS, over HTTPS,
#      from a resolver that validates DNSSEC, and takes the answer only where
#      the resolver says it validated. Another resolver is asked where the
#      first does not answer.
#   2. Takes the record for this machine with the highest version.
#   3. Downloads the program from where the record says.
#   4. Compares the program's SHA-512 with the record's, and stops where they
#      differ.
#   5. Makes a tree with it, asking where, gives the tree the publisher's
#      repository, and installs the `ops` package of that version into the
#      tree: the program that was fetched is only what does that. A tree
#      where only root may make one, as /opt/pel is, is made with sudo.
#   6. Makes it the user's current tree, and says what to add to PATH.
#
# It checks a digest, and not a signature: the digest is in the publisher's
# zone, which DNSSEC signs. `ops` checks itself again, with the signature.
# This trusts the resolver that is asked, and TLS to it.
#
# It needs: sh, curl, awk, sed, sort, uname, mktemp, and shasum or sha512sum.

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
die() { say "setup: $*"; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    -y|--yes) YES=1 ;;
    --name) [ $# -ge 2 ] || die "--name takes a name"; NAME="$2"; shift ;;
    --path) [ $# -ge 2 ] || die "--path takes a path"; TREE="$2"; shift ;;
    --repo) [ $# -ge 2 ] || die "--repo takes an address"; REPOSITORY="$2"; shift ;;
    --channel) [ $# -ge 2 ] || die "--channel takes a channel"; CHANNEL="$2"; shift ;;
    -h|--help) sed -n '2,/^$/p' "$0" 2>/dev/null | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "$1 is not something this takes: --yes, --name NAME, --path PATH, --repo ADDRESS, --channel CHANNEL" ;;
  esac
  shift
done

for tool in curl awk sed sort uname mktemp; do
  command -v "$tool" >/dev/null 2>&1 || die "$tool is needed, and is not here"
done
if command -v sha512sum >/dev/null 2>&1; then
  digest_of() { sha512sum "$1" | awk '{print $1}'; }
elif command -v shasum >/dev/null 2>&1; then
  digest_of() { shasum -a 512 "$1" | awk '{print $1}'; }
else
  die "shasum or sha512sum is needed, and neither is here"
fi

case "$(uname -s)" in
  Linux) OS=linux ;;
  Darwin) OS=darwin ;;
  *) die "there is no ops for $(uname -s)" ;;
esac
case "$(uname -m)" in
  x86_64|amd64) ARCH=x8664 ;;
  arm64|aarch64) ARCH=arm64 ;;
  *) die "there is no ops for $(uname -m)" ;;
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
    say "asked $resolver, which validated its answer"
    break
  fi
  say "$resolver did not give an answer it validated"
  RECORDS=""
done
[ -n "$RECORDS" ] || die "no resolver gave the records of ops._sig._opki.$AUTHORITY, validated"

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
[ -n "$CHOSEN" ] || die "there is no ops for $OS-$ARCH among the records of $AUTHORITY"
VERSION="${CHOSEN%% *}"
RECORD="${CHOSEN#* }"
URI="$(tag "$RECORD" u)"
WANTED="$(tag "$RECORD" d)"

case "$WANTED" in
  sha512:*) WANTED="${WANTED#sha512:}" ;;
  *) die "the record of ops $VERSION has no SHA-512 digest" ;;
esac
case "$URI" in
  https://*) ;;
  file://*) [ -n "${OPS_SETUP_ALLOW_FILE:-}" ] || die "ops $VERSION is at $URI, which is not https" ;;
  *) die "ops $VERSION is at $URI, which is not https" ;;
esac

say "fetching ops $VERSION for $OS-$ARCH from $URI"
curl -fsSL --max-time 600 "$URI" -o "$WORK/ops" || die "ops could not be fetched from $URI"
HAVE="$(digest_of "$WORK/ops")"
[ "$HAVE" = "$WANTED" ] || die "what was fetched is not ops $VERSION: its SHA-512 is $HAVE, and the record says $WANTED"
chmod 755 "$WORK/ops"
say "it is ops $VERSION: its SHA-512 is the record's"

# Where the tree is made: what was said, or what is answered. Run as
# `curl … | sh`, there is no terminal on the input, so the terminal is asked.
DEFAULT="/opt/pel"
if [ -z "$TREE" ]; then
  if [ -n "$YES" ]; then
    TREE="$DEFAULT"
  elif (: > /dev/tty) 2>/dev/null && (: < /dev/tty) 2>/dev/null; then
    printf 'Where is the tree made? [%s] ' "$DEFAULT" > /dev/tty
    IFS= read -r TREE < /dev/tty || TREE=""
    [ -n "$TREE" ] || TREE="$DEFAULT"
  else
    die "there is nobody to ask where the tree is made: say --path, or --yes for $DEFAULT"
  fi
fi

# Where the tree is to be is somebody's to make it in: the user's, or root's.
# What is root's is made with sudo, which asks for a password. What sudo runs
# makes the tree and registers nothing: the registry is the user's.
AS=""
above="$TREE"
while [ ! -e "$above" ]; do above="$(dirname "$above")"; done
if [ ! -w "$above" ] && [ "$(id -u)" -ne 0 ]; then
  command -v sudo >/dev/null 2>&1 || die "$above is not yours to make a tree in, and there is no sudo: say --path"
  say "$above is root's: the tree is made with sudo"
  AS="sudo"
fi

$AS "$WORK/ops" tree init "$NAME" "$TREE"
# The tree is given the repository, and `ops` is installed into it as the
# package it is, of the version that was fetched: what is in the tree is the
# tree's own, and is updated as any package is.
$AS "$WORK/ops" --tree "$TREE" repo add "$REPOSITORY" --channel "$CHANNEL"
$AS "$WORK/ops" --tree "$TREE" refresh
$AS "$WORK/ops" --tree "$TREE" --yes install "$PACKAGE@$VERSION"
[ -x "$TREE/bin/ops" ] || die "the package $PACKAGE@$VERSION did not put ops at $TREE/bin/ops"
say "ops $VERSION is at $TREE/bin/ops"

# The tree is made the user's current one, by the ops that is now in it, as
# the user: the first time the registry is asked for it takes the tree in.
# That says the line for the PATH, where it is not on it.
if [ "$(id -u)" -ne 0 ]; then
  "$TREE/bin/ops" tree add "$NAME" "$TREE" >/dev/null 2>&1 || true
  "$TREE/bin/ops" tree switch "$TREE"
fi
