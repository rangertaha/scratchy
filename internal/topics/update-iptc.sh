#!/usr/bin/env bash
# Writes iptc.json, the IPTC Media Topics that the database is seeded with, from
# the newest release. Parents come before their children, and retired topics
# keep the date. Needs curl and jq.
set -euo pipefail

source='https://cv.iptc.org/newscodes/mediatopic?format=json'
out="$(cd "$(dirname "$0")" && pwd)/iptc.json"
raw="$(mktemp)"
trap 'rm -f "$raw" "$out.tmp"' EXIT
curl -fsSL "$source" -o "$raw"

jq -c --arg source "$source" '
  def code: sub(".*/"; "medtop:");
  # IPTC has tags of its own for some languages.
  def tag: {"dk": "da", "se": "sv", "no-NB": "nb", "no-NN": "nn"}[.] // .;
  (.conceptSet | map({key: .qcode, value: ((.broader // [])[0] // null | if . then code else null end)}) | from_entries) as $parent
  | def level($q): if $parent[$q] then 1 + level($parent[$q]) else 1 end;
  {
    source: $source,
    released: .dateReleased,
    licence: "CC BY 4.0 (\(.licenceLink))",
    attribution: "IPTC Media Topics NewsCodes, \(.copyrightHolder)",
    topics: (.conceptSet | map({
      code: .qcode,
      name: .prefLabel["en-GB"],
      definition: (.definition["en-GB"] // ""),
      parent: ($parent[.qcode] // ""),
      level: level(.qcode),
      retired: (.retired // ""),
      labels: ((.prefLabel // {}) | with_entries(.key |= tag) | del(.["en-GB"]))
    }) | sort_by([.level, .code]))
  }' "$raw" | sed 's/},{"code"/},\n{"code"/g' >"$out.tmp"
jq -e '.topics | length > 1000' "$out.tmp" >/dev/null
mv "$out.tmp" "$out"
echo "$(jq '.topics | length' "$out") topics, released $(jq -r .released "$out")"
