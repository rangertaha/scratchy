job "jamanak.com" {
  enabled  = false
  schedule = "32 10 * * *"
  domains  = ["www.jamanak.com"]
  start_urls = [
    "http://www.jamanak.com/",
    "https://www.jamanak.com/arxiv",
    "https://www.jamanak.com/arxivpdf",
    "https://www.jamanak.com/film",
    "https://www.jamanak.com/matenashar",
  ]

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
    country  = "TR"
    city     = "Istanbul"
    wikidata = "Q406"
  }
}
