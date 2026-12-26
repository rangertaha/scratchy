job "masrawy.com" {
  enabled  = false
  schedule = "35 5 * * *"
  topics   = ["politics and government"]
  domains  = ["www.masrawy.com"]
  start_urls = [
    "https://www.masrawy.com/",
    "https://www.masrawy.com/sports/matches",
    "https://www.masrawy.com/today",
    "https://www.masrawy.com/weather",
    "https://www.masrawy.com/Weather",
    "https://www.masrawy.com/currency",
    "https://www.masrawy.com/gold",
    "https://www.masrawy.com/Gold",
    "https://www.masrawy.com/channel/news",
    "https://www.masrawy.com/channel/sports",
    "https://www.masrawy.com/horoscope",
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
    country = "EG"
  }
}
