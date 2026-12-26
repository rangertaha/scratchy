job "sigmatv.com" {
  enabled  = false
  schedule = "14 10 * * *"
  domains  = ["www.sigmatv.com"]
  start_urls = [
    "http://www.sigmatv.com/",
    "https://www.sigmatv.com/home",
    "https://www.sigmatv.com/shows",
    "https://www.sigmatv.com/shows/prwtoselido",
    "https://www.sigmatv.com/shows/xwrisperistrofes",
    "https://www.sigmatv.com/shows/mundial",
    "https://www.sigmatv.com/shows/CyprusEatingAwards",
    "https://www.sigmatv.com/shows/chrisomagiremata",
    "https://www.sigmatv.com/shows/poullaki",
    "https://www.sigmatv.com/shows/kids",
    "https://www.sigmatv.com/shows/elapareme",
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
    country = "CY"
  }
}
