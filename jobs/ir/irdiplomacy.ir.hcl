job "irdiplomacy.ir" {
  enabled  = false
  schedule = "36 13 * * *"
  topics   = ["government", "politics and government"]
  domains  = ["www.irdiplomacy.ir"]
  start_urls = [
    "http://www.irdiplomacy.ir/",
    "http://www.irdiplomacy.ir/fa",
    "http://www.irdiplomacy.ir/fa/link",
    "http://www.irdiplomacy.ir/fa/contactus",
    "http://www.irdiplomacy.ir/en",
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
    country = "IR"
  }
}
