job "zamanalwsl.net" {
  enabled  = false
  schedule = "22 14 * * *"
  domains  = ["en.zamanalwsl.net"]
  start_urls = [
    "https://en.zamanalwsl.net/",
    "https://en.zamanalwsl.net/xml/rss.php",
    "https://en.zamanalwsl.net/page/xml/rss.php",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["en.zamanalwsl.net"]
    allow         = ["^/xml/rss\\.php$", "^/page/xml/rss\\.php$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/news/[a-z0-9-]+/\\d+/?$"]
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
    country = "SY"
  }
}
