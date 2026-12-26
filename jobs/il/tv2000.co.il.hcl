job "tv2000.co.il" {
  enabled  = false
  schedule = "46 13 * * *"
  domains  = ["www.tv2000.co.il"]
  start_urls = [
    "https://www.tv2000.co.il/",
    "https://www.tv2000.co.il/news",
    "https://www.tv2000.co.il/vod",
    "https://www.tv2000.co.il/siddur",
    "https://www.tv2000.co.il/newspaper",
    "https://www.tv2000.co.il/gallery/all",
    "https://www.tv2000.co.il/jobs",
    "https://www.tv2000.co.il/kids/",
    "https://www.tv2000.co.il/lifestyle",
    "https://www.tv2000.co.il/shorts",
    "https://www.tv2000.co.il/posts",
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
    country = "IL"
  }
}
