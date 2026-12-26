job "affiches.fr" {
  title       = "Q3230394"
  description = "Q3230394, from Wikidata Q3230394"
  lang        = "fr"
  domains     = ["affiches.fr"]
  start_urls = [
    "https://www.affiches.fr/",
    "https://www.affiches.fr/feed/",
  ]

  rule {
    id     = "articles"
    chance = 0.9
    allow  = ["/20\\d\\d/\\d\\d/[^/?]"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "links"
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

  rule {
    id            = "feeds"
    allow         = ["^/feed/$"]
    content_types = ["xml"]
  }

  # The site does not state what its pages are, so its articles are told by their address.
  extractor "article" {
    extends = "article"

    # Every page of the site says it is the front page.
    root {
      selector {
        kind  = "css"
        value = "html"
      }
    }

    prop "body" {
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
    country  = "FR"
    city     = "Grenoble"
    wikidata = "Q1289"
  }
}
