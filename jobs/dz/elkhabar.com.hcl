job "elkhabar.com" {
  enabled  = false
  schedule = "45 16 * * *"
  topics   = ["disciplinary action in sport", "sport"]
  domains  = ["www.elkhabar.com"]
  start_urls = [
    "https://www.elkhabar.com/",
    "https://www.elkhabar.com/nation",
    "https://www.elkhabar.com/economie",
    "https://www.elkhabar.com/sport",
    "https://www.elkhabar.com/monde",
    "https://www.elkhabar.com/societe",
    "https://www.elkhabar.com/islam",
    "https://www.elkhabar.com/hightech",
    "https://www.elkhabar.com/sante",
    "https://www.elkhabar.com/login",
    "https://www.elkhabar.com/member/offers",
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
    country = "DZ"
  }
}
