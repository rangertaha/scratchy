job "edebiyyatqazeti.az" {
  schedule = "2 22 * * *"
  domains  = ["edebiyyatqazeti.az"]
  start_urls = [
    "http://edebiyyatqazeti.az/",
    "https://edebiyyatqazeti.az/haqqimizda",
    "https://edebiyyatqazeti.az/elaqe",
    "https://edebiyyatqazeti.az/news/gundem",
    "https://edebiyyatqazeti.az/news/poeziya",
    "https://edebiyyatqazeti.az/news/proza",
    "https://edebiyyatqazeti.az/news/muzakire",
    "https://edebiyyatqazeti.az/news/sience",
    "https://edebiyyatqazeti.az/news/diger",
    "https://edebiyyatqazeti.az/news/tranlations",
    "https://edebiyyatqazeti.az/news/incesenet",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/elaqe$",
      "^/haqqimizda$",
      "^/news/diger$",
      "^/news/gundem$",
      "^/news/incesenet$",
      "^/news/muzakire$",
      "^/news/poeziya$",
      "^/news/proza$",
      "^/news/sience$",
      "^/news/tranlations$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "AZ"
    city     = "Baku"
    wikidata = "Q9248"
  }
}
