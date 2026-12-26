job "ettelaat.com" {
  enabled  = false
  schedule = "21 20 * * *"
  domains  = ["www.ettelaat.com"]
  start_urls = [
    "http://www.ettelaat.com/",
    "https://www.ettelaat.com/issue/latest",
    "https://www.ettelaat.com/service/tv",
    "https://www.ettelaat.com/archive",
    "https://www.ettelaat.com/service/society",
    "https://www.ettelaat.com/service/culture",
    "https://www.ettelaat.com/service/economy",
    "https://www.ettelaat.com/service/politics",
    "https://www.ettelaat.com/service/sports",
    "https://www.ettelaat.com/service/world",
    "https://www.ettelaat.com/service/provinces",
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
