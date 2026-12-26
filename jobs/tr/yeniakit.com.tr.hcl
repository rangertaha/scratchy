job "yeniakit.com.tr" {
  enabled  = false
  schedule = "16 19 * * *"
  domains  = ["www.yeniakit.com.tr"]
  start_urls = [
    "http://www.yeniakit.com.tr/",
    "https://www.yeniakit.com.tr/rss.xml",
    "https://www.yeniakit.com.tr/rss/haber/siyaset",
    "https://www.yeniakit.com.tr/rss/haber/teknoloji",
    "https://www.yeniakit.com.tr/rss/haber/spor",
    "https://www.yeniakit.com.tr/rss/haber/dunya",
    "https://www.yeniakit.com.tr/rss/haber/aktuel",
    "https://www.yeniakit.com.tr/rss/haber/ekonomi",
    "https://www.yeniakit.com.tr/rss/haber/gundem",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.yeniakit.com.tr"]
    allow = [
      "^/rss\\.xml$",
      "^/rss/haber/siyaset$",
      "^/rss/haber/teknoloji$",
      "^/rss/haber/spor$",
      "^/rss/haber/dunya$",
      "^/rss/haber/aktuel$",
      "^/rss/haber/ekonomi$",
      "^/rss/haber/gundem$",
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
    country = "TR"
  }
}
