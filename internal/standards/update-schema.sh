#!/usr/bin/env bash
# Writes schema.json, the types and properties of schema.org that the database
# is seeded with, from the newest release. Needs curl and jq.
set -euo pipefail

source='https://schema.org/version/latest/schemaorg-current-https.jsonld'
out="$(cd "$(dirname "$0")" && pwd)/schema.json"
raw="$(mktemp)"
trap 'rm -f "$raw" "$out.tmp"' EXIT
curl -fsSL "$source" -o "$raw"

jq -c '
  def list: if . == null then [] elif type == "array" then . else [.] end;
  def names: list | map(."@id" | select(startswith("schema:")) | sub("^schema:"; ""));
  def text: if type == "object" then ."@value" else . end;
  # The first sentence, without the marks of links.
  def short: (text // "") | gsub("\\[\\[(?<x>[^\\]]+)\\]\\]"; .x) | gsub("\\[(?<x>[^\\]]+)\\]\\([^)]*\\)"; .x)
    | gsub("<[^>]*>"; "") | gsub("&#x2014;"; " - ") | gsub("&lt;"; "<") | gsub("&gt;"; ">") | gsub("\\s+"; " ") | sub("^ "; "")
    | (capture("^(?<s>.{12,}?[.!?])( |$)") // {s: .}).s | .[0:300];
  {
    types: [."@graph"[] | select((."@type" | list | index("rdfs:Class")) and (."@id" | startswith("schema:")))
      | select(."schema:supersededBy" == null)
      | {name: (."rdfs:label" | text), parents: (."rdfs:subClassOf" | names), description: (."rdfs:comment" | short)}] | sort_by(.name),
    props: [."@graph"[] | select((."@type" | list | index("rdf:Property")) and (."@id" | startswith("schema:")))
      | select(."schema:supersededBy" == null)
      | {name: (."rdfs:label" | text), on: (."schema:domainIncludes" | names), values: (."schema:rangeIncludes" | names), description: (."rdfs:comment" | short)}] | sort_by(.name)
  }' "$raw" | sed 's/},{"name"/},\n{"name"/g' >"$out.tmp"
jq -e '(.types | length > 700) and (.props | length > 1000)' "$out.tmp" >/dev/null
mv "$out.tmp" "$out"
echo "$(jq '.types | length' "$out") types and $(jq '.props | length' "$out") properties"
