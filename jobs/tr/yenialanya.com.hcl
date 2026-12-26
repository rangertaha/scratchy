job "yenialanya.com" {
  enabled  = false
  schedule = "53 5 * * *"
  domains  = ["www.yenialanya.com"]
  start_urls = [
    "https://www.yenialanya.com/",
    "https://www.yenialanya.com/arama",
    "https://www.yenialanya.com/kunye",
    "https://www.yenialanya.com/iletisim",
    "https://www.yenialanya.com/member/login",
    "https://www.yenialanya.com/yazarlar",
    "https://www.yenialanya.com/roportaj",
    "https://www.yenialanya.com/biyografi",
    "https://www.yenialanya.com/arsiv",
    "https://www.yenialanya.com/video",
    "https://www.yenialanya.com/ilan",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/member/login$"]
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
    country = "TR"
  }
}
