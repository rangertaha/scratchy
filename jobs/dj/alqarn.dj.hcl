job "alqarn.dj" {
  title       = "Al Qarn"
  description = "Al Qarn, from Wikidata Q12191255"
  lang        = "ar"
  domains     = ["alqarn.dj"]
  start_urls  = ["http://www.alqarn.dj/"]

  rule {
    id     = "articles"
    chance = 0.9
    allow  = ["^/article/"]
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
    country = "DJ"
  }
}
