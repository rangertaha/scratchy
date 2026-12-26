job "vietnamnews.vn" {
  enabled  = false
  schedule = "25 18 * * *"
  topics   = ["society", "sport"]
  domains  = ["vietnamnews.vn"]
  start_urls = [
    "https://vietnamnews.vn/",
    "https://vietnamnews.vn/economy",
    "https://vietnamnews.vn/society",
    "https://vietnamnews.vn/sports",
    "https://vietnamnews.vn/environment",
    "https://vietnamnews.vn/opinion",
    "https://vietnamnews.vn/world",
    "https://vietnamnews.vn/sunday",
    "https://vietnamnews.vn/travel",
    "https://vietnamnews.vn/bizhub",
    "https://vietnamnews.vn/ovietnam",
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
    country  = "VN"
    city     = "Hanoi"
    wikidata = "Q1858"
  }
}
