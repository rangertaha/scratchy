job "sharghdaily.com" {
  enabled  = false
  schedule = "10 19 * * *"
  topics   = ["lifestyle", "lifestyle and leisure", "trend"]
  domains  = ["www.sharghdaily.com"]
  start_urls = [
    "https://www.sharghdaily.com/",
    "https://www.sharghdaily.com/feeds/",
    "https://www.sharghdaily.com/en",
    "https://www.sharghdaily.com/ar",
    "https://www.sharghdaily.com/fa",
    "https://www.sharghdaily.com/newsstudios/search/",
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
