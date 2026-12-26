job "snd.ps" {
  enabled  = false
  schedule = "5 19 * * *"
  domains  = ["snd.ps"]
  start_urls = [
    "https://snd.ps/",
    "https://snd.ps/rss/category/all",
    "https://snd.ps/rss/category/28",
    "https://snd.ps/rss/category/15",
    "https://snd.ps/rss/category/23",
    "https://snd.ps/rss/category/24",
    "https://snd.ps/rss/category/5",
    "https://snd.ps/rss/category/22",
    "https://snd.ps/rss/category/29",
    "https://snd.ps/rss/category/10",
    "https://snd.ps/rss/category/2",
    "https://snd.ps/rss/category/3",
    "https://snd.ps/rss/category/4",
    "https://snd.ps/rss/category/6",
    "https://snd.ps/rss/category/7",
    "https://snd.ps/rss/category/16",
  ]

  rule {
    id    = "feeds"
    hosts = ["snd.ps"]
    allow = [
      "^/rss/category/all$",
      "^/rss/category/28$",
      "^/rss/category/15$",
      "^/rss/category/23$",
      "^/rss/category/24$",
      "^/rss/category/5$",
      "^/rss/category/22$",
      "^/rss/category/29$",
      "^/rss/category/10$",
      "^/rss/category/2$",
      "^/rss/category/3$",
      "^/rss/category/4$",
      "^/rss/category/6$",
      "^/rss/category/7$",
      "^/rss/category/16$",
    ]
    content_types = ["xml"]
  }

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
    country = "PS"
  }
}
