job "annahar.com" {
  enabled  = false
  schedule = "2 2 * * *"
  domains  = ["www.annahar.com"]
  start_urls = [
    "https://www.annahar.com/",
    "https://www.annahar.com/programs",
    "https://www.annahar.com/international/iran",
    "https://www.annahar.com/lebanon",
    "https://www.annahar.com/lebanon/politics",
    "https://www.annahar.com/lebanon/society",
    "https://www.annahar.com/lebanon/whispers",
    "https://www.annahar.com/economy",
    "https://www.annahar.com/articles",
    "https://www.annahar.com/articles/opinion",
    "https://www.annahar.com/articles/voices",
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
    country = "LB"
  }
}
