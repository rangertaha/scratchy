job "mazsihisz.hu" {
  title       = "Q120000230"
  description = "Q120000230, from Wikidata Q120000230"
  lang        = "hu"
  enabled     = false
  domains     = ["mazsihisz.hu"]
  start_urls = [
    "https://mazsihisz.hu/kozossegeink/zsido-sajto/uj-elet-a-magyarorszagi-zsido-hitkozsegek-szovetsegenek-lapja",
  ]

  rule {
    id = "articles"
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "HU"
    city     = "Budapest"
    wikidata = "Q1781"
  }
}
