job "becsinaplo.at" {
  schedule   = "54 18 * * *"
  domains    = ["www.becsinaplo.at"]
  start_urls = ["https://www.becsinaplo.at/", "https://www.becsinaplo.at/blog-feed.xml"]

  rule {
    id            = "feeds"
    hosts         = ["www.becsinaplo.at"]
    allow         = ["^/blog\\-feed\\.xml$"]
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
    country  = "AT"
    city     = "Vienna"
    wikidata = "Q1741"
  }
}
