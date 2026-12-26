job "project.edu.tw" {
  enabled  = false
  schedule = "48 20 * * *"
  topics   = ["education"]
  domains  = ["aade.project.edu.tw"]
  start_urls = [
    "https://aade.project.edu.tw/",
    "https://aade.project.edu.tw/webnavigation",
    "https://aade.project.edu.tw/plan",
    "https://aade.project.edu.tw/example",
    "https://aade.project.edu.tw/publish",
    "https://aade.project.edu.tw/life",
    "https://aade.project.edu.tw/news",
    "https://aade.project.edu.tw/partner",
    "https://aade.project.edu.tw/en",
    "https://aade.project.edu.tw/annetimes",
    "https://aade.project.edu.tw/contact",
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
    country  = "TW"
    city     = "Taiwan"
    wikidata = "Q865"
  }
}
