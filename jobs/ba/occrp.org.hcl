job "occrp.org" {
  title   = "Organized Crime and Corruption Reporting Project"
  lang    = "en"
  domains = ["occrp.org"]
  start_urls = [
    "https://occrp.org/",
    "https://www.occrp.org/en/feed",
    "https://www.occrp.org/en/investigations/feed",
    "https://www.occrp.org/en/scoops/feed",
  ]

  rule {
    id     = "articles"
    chance = 0.9
    allow  = ["^/[^?]+/[^/?]*-[^/?]*-[^/?]*-[^/?]*/?([?]|$)"]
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
    allow         = ["^/en/feed$", "^/en/investigations/feed$", "^/en/scoops/feed$"]
    content_types = ["xml"]
  }

  # The site does not state what its pages are, so its articles are told by their address.
  extractor "article" {
    extends = "article"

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
    country = "BA"
  }
}
