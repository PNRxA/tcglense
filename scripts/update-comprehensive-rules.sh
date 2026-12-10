#!/usr/bin/env bash
#
# Update the vendored Magic: The Gathering Comprehensive Rules.
#
# Fetches the official rules page, finds the current dated text file it links
# (https://media.wizards.com/<year>/downloads/MagicCompRules <YYYYMMDD>.txt — the
# href carries a literal space), and downloads it verbatim over
# api/src/catalog/rules/mtg/comprehensive-rules.txt. The file is kept byte-for-byte
# as Wizards publishes it (UTF-8 BOM, CRLF), so the diff is the rules change and
# nothing else. Prints the old -> new effective date.
#
# Run from anywhere:  ./scripts/update-comprehensive-rules.sh
#
# Then: bump VENDORED_EFFECTIVE_DATE in api/src/catalog/rules/mtg.rs to the new
# date, run `cargo test` in api/ (the parser tests pin what the file must still
# contain; ts-rs regenerates nothing unless a DTO changed), review the diff (the
# .txt, that const, and any test naming a renumbered rule), and open a PR. See
# docs/operations.md ("Updating the Comprehensive Rules").
#
# Prerequisites: curl on PATH.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
TARGET="$ROOT_DIR/api/src/catalog/rules/mtg/comprehensive-rules.txt"
RULES_PAGE="https://magic.wizards.com/en/rules"

red()  { printf '\033[31m%s\033[0m\n' "$*" >&2; }
bold() { printf '\033[1m%s\033[0m\n' "$*"; }

# The effective date a rules file states, e.g. "November 6, 2026" (empty if none).
effective_date() {
  [ -f "$1" ] || return 0
  grep -a -m1 -o 'These rules are effective as of [^.]*' "$1" \
    | sed 's/^These rules are effective as of //' || true
}

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

bold "Fetching $RULES_PAGE"
curl --fail --silent --show-error --location "$RULES_PAGE" -o "$tmp_dir/rules.html"

# The page links the .txt alongside the .pdf/.docx; take the newest-named one.
url="$(grep -o 'https://media\.wizards\.com/[^"]*MagicCompRules[^"]*\.txt' "$tmp_dir/rules.html" \
  | sort -u | tail -n 1 || true)"
if [ -z "$url" ]; then
  red "No MagicCompRules .txt link found on $RULES_PAGE — has the page changed?"
  exit 1
fi
url="${url// /%20}"
bold "Downloading $url"
curl --fail --silent --show-error --location "$url" -o "$tmp_dir/rules.txt"

new_date="$(effective_date "$tmp_dir/rules.txt")"
if [ -z "$new_date" ]; then
  red "The downloaded file states no effective date — not a Comprehensive Rules file?"
  exit 1
fi
old_date="$(effective_date "$TARGET")"

if [ -f "$TARGET" ] && cmp -s "$tmp_dir/rules.txt" "$TARGET"; then
  bold "Already current: effective ${old_date:-unknown}. Nothing to do."
  exit 0
fi

cp "$tmp_dir/rules.txt" "$TARGET"
bold "Comprehensive Rules: ${old_date:-none} -> $new_date"
echo "Next: bump VENDORED_EFFECTIVE_DATE in api/src/catalog/rules/mtg.rs to the new date (ISO YYYY-MM-DD),"
echo "      cd api && cargo test   (parser + ts-rs), then review 'git diff --stat' — expect the .txt,"
echo "      that const, and any test naming a renumbered rule — and open a PR."
