job "rijeka.hr" {
  enabled  = false
  schedule = "55 18 * * *"
  domains  = ["www.rijeka.hr"]
  start_urls = [
    "https://www.rijeka.hr/mjesni-odbori/drenova/informativni-list-mo/",
    "https://www.rijeka.hr/feed/",
    "https://www.rijeka.hr/comments/feed/",
    "https://www.rijeka.hr/it/feed/",
    "https://www.rijeka.hr/it/comments/feed/",
    "https://www.rijeka.hr/en/feed/",
    "https://www.rijeka.hr/en/comments/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/mjesni-odbori/drenova/informativni-list-mo/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.rijeka.hr"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/it/feed/$",
      "^/it/comments/feed/$",
      "^/en/feed/$",
      "^/en/comments/feed/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country  = "HR"
    city     = "Rijeka"
    wikidata = "Q1647"
  }
}
