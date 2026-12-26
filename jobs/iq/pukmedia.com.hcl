job "pukmedia.com" {
  enabled  = false
  schedule = "38 14 * * *"
  domains  = ["www.pukmedia.com"]
  start_urls = [
    "https://www.pukmedia.com/",
    "https://www.pukmedia.com/TR/Home",
    "https://www.pukmedia.com/PE/Home",
    "https://www.pukmedia.com/EN/Home",
    "https://www.pukmedia.com/AR/Home",
    "https://www.pukmedia.com/KK/Home",
    "https://www.pukmedia.com/KS/Rss",
    "https://www.pukmedia.com/KS/Aboutus",
    "https://www.pukmedia.com/KS/Contact",
    "https://www.pukmedia.com/KS/Archive",
    "https://www.pukmedia.com/KS/Article",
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
    country = "IQ"
  }
}
