job "opinion.com.bo" {
  enabled    = false
  schedule   = "28 10 * * *"
  topics     = ["politics and government"]
  domains    = ["www.opinion.com.bo"]
  start_urls = ["https://www.opinion.com.bo/", "https://www.opinion.com.bo/rss/"]

  rule {
    id            = "feeds"
    hosts         = ["www.opinion.com.bo"]
    allow         = ["^/rss/$"]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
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

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "BO"
    city     = "Cochabamba"
    wikidata = "Q183124"
  }
}
