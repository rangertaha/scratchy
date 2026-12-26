job "epoch.org.il" {
  enabled  = false
  schedule = "15 15 * * *"
  domains  = ["epoch.org.il"]
  start_urls = [
    "https://epoch.org.il/",
    "https://epoch.org.il/category/news/",
    "https://epoch.org.il/category/geopolitics/",
    "https://epoch.org.il/category/philosophy/",
    "https://epoch.org.il/category/history/",
    "https://epoch.org.il/category/psychology/",
    "https://epoch.org.il/videos/",
    "https://epoch.org.il/podcasts/",
    "https://epoch.org.il/magazine/",
    "https://epoch.org.il/search/",
    "https://epoch.org.il/category/opinion/",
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
